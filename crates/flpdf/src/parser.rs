//! PDF object and content-stream parsing.
//!
//! qpdf correspondence: QPDFParser.cc live file-object parsing plus slice object/content consumer boundaries.
//!
use crate::global::Limits;
use crate::object_handle::{DocumentResolver, ObjectHandle, ObjectValue, NO_PARSED_OFFSET};
use crate::tokenizer::{PushedLiveToken, PushedSimpleToken, Token, TokenType, Tokenizer};
use crate::{Error, ErrorCode, Exc, ObjectRef, Result};
use std::rc::{Rc, Weak};

/// Supplies handles created while building the parser's object graph: the
/// canonical indirect [`ObjectHandle`] for an `N G R` reference and, for a
/// live document parser, the owning context for direct values.
///
/// This lets `Parser` reach `Pdf::get_object_handle` without depending on
/// `Pdf<R>`'s reader-generic type (which would create a dependency cycle
/// between this module and `reader.rs`). `Pdf<R>` implements this trait by
/// delegating to its own inherent `get_object_handle` method.
pub(crate) trait HandleResolver {
    fn indirect_handle(&mut self, object_ref: ObjectRef) -> ObjectHandle;

    /// Construct a detached indirect handle while retaining the source token
    /// position when the caller explicitly needs source provenance. The live
    /// document resolver keeps the canonical object's own parsed offset;
    /// source-only resolvers may override this to retain the reference token.
    fn indirect_handle_at(&mut self, object_ref: ObjectRef, offset: i64) -> ObjectHandle {
        let _ = offset;
        self.indirect_handle(object_ref)
    }

    /// Construct a direct value with the parser's owning document context.
    ///
    /// The default is deliberately contextless for explicit parsing and other
    /// detached consumers. The live document adapter overrides it with the
    /// same weak resolver carried by canonical indirect handles, matching
    /// qpdf's `QPDFParser` passing its `QPDF*` to every non-null value it
    /// creates (`libqpdf/QPDFParser.cc:394-444`).
    fn direct_handle(&mut self, value: ObjectValue) -> ObjectHandle {
        ObjectHandle::from_value(value)
    }

    /// Construct a direct value while applying the parser position that qpdf
    /// records on the value. Live parsers that read a sliced source can
    /// override this to translate local token positions into file offsets.
    fn direct_handle_at(&mut self, value: ObjectValue, offset: i64) -> ObjectHandle {
        let handle = self.direct_handle(value);
        if let Some(description) = self.description_template() {
            handle.set_shared_description(description, offset);
        } else {
            handle.set_parsed_offset_if_unset(offset);
        }
        handle
    }

    /// Return the one qpdf-style description template shared by this parse
    /// call, if the caller has an observable object-description context.
    /// Detached legacy materialization keeps the default `None`.
    fn description_template(&self) -> Option<Rc<Vec<u8>>> {
        None
    }

    /// Return the object description used by qpdf when a parser warning is
    /// thrown without an owning document (`QPDFParser.cc:487-498`).
    fn contextless_warning_object_description(&self) -> Option<Vec<u8>> {
        None
    }

    /// Enter this parse call's document-level re-entrancy guard, mirroring
    /// `QPDF::ParseGuard`'s constructor calling `QPDF::inParse(true)`
    /// (`include/qpdf/QPDF.hh:797-816`, `libqpdf/QPDF.cc:475-485`). qpdf skips
    /// the guard entirely when its `QPDF*` is null; the default no-op gives
    /// contextless/detached resolvers the same behavior.
    fn begin_parse(&self) -> Result<()> {
        Ok(())
    }

    /// Leave this parse call's re-entrancy guard, mirroring `QPDF::ParseGuard`'s
    /// destructor calling `QPDF::inParse(false)`. The live document parser
    /// calls this after both a successful and a failed parse, matching
    /// `ParseGuard` being a stack-local object whose destructor always runs.
    fn end_parse(&self) {}
}

/// Decrypts one literal PDF string while the file-object parser still owns
/// its token bytes.
///
/// qpdf correspondence: `QPDFObjectHandle::StringDecrypter`
/// (`include/qpdf/QPDFObjectHandle.hh:192-200`) as invoked by
/// `QPDFParser::parse` (`libqpdf/QPDFParser.cc:114-121,327-365`).
pub(crate) trait StringDecrypter {
    fn decrypt_string(&mut self, bytes: &mut Vec<u8>) -> Result<()>;
}

/// The narrow live-input surface that qpdf's `InputSource` gives
/// `QPDFTokenizer`: observe the current position, consume one byte, and give
/// back the one delimiter byte that terminated a token.
///
/// qpdf correspondence: `InputSource::tell`/`read`/`unreadCh`
/// (`include/qpdf/InputSource.hh:69-85`) as consumed by
/// `QPDFTokenizer::nextToken` (`libqpdf/QPDFTokenizer.cc:912-964`).
pub(crate) trait LiveInput {
    fn tell(&mut self) -> Result<u64>;
    fn seek(&mut self, offset: u64) -> Result<()>;
    fn read_byte(&mut self) -> Result<Option<u8>>;
    fn unread_byte(&mut self) -> Result<()>;
    /// qpdf's `InputSource::read`: fill as much of `buffer` as the input
    /// still has and return how many bytes that was, 0 at EOF.
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize> {
        let mut count = 0;
        while count < buffer.len() {
            let Some(byte) = self.read_byte()? else {
                break;
            };
            buffer[count] = byte;
            count += 1;
        }
        Ok(count)
    }
    /// Settle any adapter-owned read-ahead before another owner operation
    /// observes the shared input source. Source adapters without read-ahead
    /// need no action.
    fn finish(&mut self) -> Result<()> {
        Ok(())
    }
    fn set_last_offset(&mut self, _offset: u64) {}
}

impl<I: LiveInput + ?Sized> LiveInput for Box<I> {
    fn tell(&mut self) -> Result<u64> {
        (**self).tell()
    }

    fn seek(&mut self, offset: u64) -> Result<()> {
        (**self).seek(offset)
    }

    fn read_byte(&mut self) -> Result<Option<u8>> {
        (**self).read_byte()
    }

    fn unread_byte(&mut self) -> Result<()> {
        (**self).unread_byte()
    }

    fn finish(&mut self) -> Result<()> {
        (**self).finish()
    }

    fn set_last_offset(&mut self, offset: u64) {
        (**self).set_last_offset(offset);
    }
}

/// A decoded object-stream member is still consumed by qpdf's same
/// `QPDFParser`; only its coordinate system changes from file-relative to
/// decoded-stream-relative.  Keep the in-memory input adapter here rather
/// than falling back to `Parser`'s strict slice path, so file objects and
/// ObjStm members make exactly the same token/recovery decisions.
pub(crate) struct SliceLiveInput<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> SliceLiveInput<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    pub(crate) fn position(&self) -> usize {
        self.position
    }

    pub(crate) fn seek_to(&mut self, position: usize) -> Result<()> {
        self.seek(position as u64)
    }
}

impl LiveInput for SliceLiveInput<'_> {
    fn tell(&mut self) -> Result<u64> {
        Ok(self.position as u64)
    }

    fn seek(&mut self, offset: u64) -> Result<()> {
        #[cfg(target_pointer_width = "64")]
        let position = offset as usize;
        #[cfg(not(target_pointer_width = "64"))]
        let position = usize::try_from(offset)
            .map_err(|_| Error::Internal("slice live-input offset does not fit usize".into()))?;
        if position > self.bytes.len() {
            return Err(Error::parse(position, "seek past end of parser input"));
        }
        self.position = position;
        Ok(())
    }

    fn read_byte(&mut self) -> Result<Option<u8>> {
        let byte = self.bytes.get(self.position).copied();
        if byte.is_some() {
            self.position += 1;
        }
        Ok(byte)
    }

    fn unread_byte(&mut self) -> Result<()> {
        self.position = self
            .position
            .checked_sub(1)
            .ok_or_else(|| Error::Internal("live tokenizer unread before input start".into()))?;
        Ok(())
    }
}

/// Explicit parsing has no owning document. Keep an unresolved handle for a
/// nested reference; the public parser boundary rejects such detached
/// references before returning the value.
#[derive(Default)]
struct DetachedHandles {
    description_template: Option<Rc<Vec<u8>>>,
    warning_object_description: Option<Vec<u8>>,
}

impl HandleResolver for DetachedHandles {
    fn indirect_handle(&mut self, object_ref: ObjectRef) -> ObjectHandle {
        ObjectHandle::new_indirect_unresolved(object_ref, NO_PARSED_OFFSET)
    }

    fn description_template(&self) -> Option<Rc<Vec<u8>>> {
        self.description_template.as_ref().map(Rc::clone)
    }

    fn contextless_warning_object_description(&self) -> Option<Vec<u8>> {
        self.warning_object_description.clone()
    }
}

/// Pulls exactly one token at a time from a live [`LiveInput`] through the
/// existing qpdf-shaped push tokenizer.
///
/// A token's terminating delimiter is the only byte this adapter replays:
/// `Tokenizer::get_token` reports that delimiter and qpdf calls
/// `InputSource::fastUnread(true)` before exposing the token. Completed token
/// bytes are never buffered or reparsed.
pub(crate) struct LiveTokenSource<'input, I: LiveInput> {
    input: &'input mut I,
    tokenizer: Tokenizer<'static>,
    last_offset: usize,
}

/// Token result used by the qpdf-shaped live parser. Integer candidates are
/// consumed from the tokenizer's reusable buffers and retain only the parsed
/// value plus their source range. Other token kinds keep the existing owned
/// representation because names, strings, diagnostics, and replayed tokens
/// may outlive the tokenizer call.
#[derive(Clone, Debug)]
enum LiveToken {
    Integer {
        value: i64,
        start: usize,
        end: usize,
    },
    Bool {
        value: bool,
        start: usize,
        end: usize,
    },
    Simple {
        token_type: TokenType,
        start: usize,
        end: usize,
    },
    Owned(Token),
}

#[derive(Clone, Copy)]
struct PendingInteger {
    value: i64,
    start: usize,
}

impl LiveToken {
    fn token_type(&self) -> TokenType {
        match self {
            Self::Integer { .. } => TokenType::Integer,
            Self::Bool { .. } => TokenType::Bool,
            Self::Simple { token_type, .. } => *token_type,
            Self::Owned(token) => token.token_type,
        }
    }

    fn start(&self) -> usize {
        match self {
            Self::Integer { start, .. } => *start,
            Self::Bool { start, .. } | Self::Simple { start, .. } => *start,
            Self::Owned(token) => token.start,
        }
    }

    fn end(&self) -> usize {
        match self {
            Self::Integer { end, .. } => *end,
            Self::Bool { end, .. } | Self::Simple { end, .. } => *end,
            Self::Owned(token) => token.end,
        }
    }

    fn is_word_value(&self, value: &[u8]) -> bool {
        matches!(
            self,
            Self::Owned(token) if token.is_word_value(value)
        )
    }
}

impl<'input, I: LiveInput> LiveTokenSource<'input, I> {
    pub(crate) fn new(input: &'input mut I) -> Self {
        let mut tokenizer = Tokenizer::push();
        // qpdf's document-owned tokenizer enables EOF before all parser
        // consumers use it (`QPDF.cc:208`). Push EOF is already a token in
        // flpdf too; retain the policy here so this adapter remains the live
        // equivalent of that shared tokenizer.
        tokenizer.allow_eof();
        Self {
            input,
            tokenizer,
            last_offset: 0,
        }
    }

    pub(crate) fn tell(&mut self) -> Result<u64> {
        self.input.tell()
    }

    pub(crate) fn last_offset(&self) -> usize {
        self.last_offset
    }

    fn seek(&mut self, offset: u64) -> Result<()> {
        self.input.seek(offset)
    }

    pub(crate) fn next_token(&mut self) -> Result<Token> {
        loop {
            match self.input.read_byte()? {
                Some(byte) => self.tokenizer.present_character(byte).map_err(|error| {
                    Error::Internal(format!("live tokenizer state error: {error:?}"))
                })?,
                None => {
                    // cov:ignore-start: push-mode EOF presentation is infallible for every
                    // tokenizer state; this is defensive propagation for a future state.
                    self.tokenizer.present_eof().map_err(|error| {
                        Error::Internal(format!("live tokenizer state error: {error:?}"))
                    })?
                    // cov:ignore-end
                }
            }

            let Some(pushed) = self.tokenizer.get_token() else {
                continue;
            };
            let (start, end) = self.set_token_offsets(pushed.token.raw.len(), pushed.unread)?;
            let mut token = pushed.token;
            token.start = start;
            token.error_offset = start;
            token.end = end;
            self.last_offset = start;
            return Ok(token);
        }
    }

    fn next_live_token(&mut self) -> Result<LiveToken> {
        loop {
            match self.input.read_byte()? {
                // cov:ignore-start: each loop drains a ready token before the next input byte.
                Some(byte) => self.tokenizer.present_character(byte).map_err(|error| {
                    Error::Internal(format!("live tokenizer state error: {error:?}"))
                })?,
                None => self.tokenizer.present_eof().map_err(|error| {
                    Error::Internal(format!("live tokenizer state error: {error:?}"))
                })?,
                // cov:ignore-end
            }

            if let Some(pushed) = self.tokenizer.get_live_token() {
                match pushed {
                    PushedLiveToken::Integer(pushed) => {
                        // Settle the delimiter unread and the last-token
                        // offset before raising a conversion failure. qpdf
                        // finishes both inside `QPDFTokenizer::nextToken`
                        // (`QPDFTokenizer.cc:961-968`) and only throws the
                        // `QUtil::string_to_ll` range error afterwards, from
                        // `QPDFParser::parse` (`QPDFParser.cc:87-88`), so a
                        // caught overflow leaves the input where the next
                        // read expects it.
                        let (start, end) = self.set_token_offsets(pushed.raw_len, pushed.unread)?;
                        self.last_offset = start;
                        return Ok(LiveToken::Integer {
                            value: pushed.value?,
                            start,
                            end,
                        });
                    }
                    PushedLiveToken::Simple(pushed) => match pushed {
                        PushedSimpleToken::Bool {
                            value,
                            raw_len,
                            unread,
                        } => {
                            let (start, end) = self.set_token_offsets(raw_len, unread)?;
                            self.last_offset = start;
                            return Ok(LiveToken::Bool { value, start, end });
                        }
                        PushedSimpleToken::Simple {
                            token_type,
                            raw_len,
                            unread,
                        } => {
                            let (start, end) = self.set_token_offsets(raw_len, unread)?;
                            self.last_offset = start;
                            return Ok(LiveToken::Simple {
                                token_type,
                                start,
                                end,
                            });
                        }
                    },
                    PushedLiveToken::Owned(pushed) => {
                        let (start, end) = self.set_token_offsets(pushed.raw_len, pushed.unread)?;
                        self.last_offset = start;
                        return Ok(LiveToken::Owned(Token::from_parts(
                            pushed.token_type,
                            pushed.value,
                            Vec::new(),
                            pushed.error_message,
                            start..end,
                        )));
                    }
                }
            }

            let Some(pushed) = self.tokenizer.get_token() else {
                continue;
            };

            let (start, end) = self.set_token_offsets(pushed.token.raw.len(), pushed.unread)?;
            let mut token = pushed.token;
            token.start = start;
            token.error_offset = start;
            token.end = end;
            self.last_offset = start;
            return Ok(LiveToken::Owned(token));
        }
    }

    fn set_token_offsets(&mut self, raw_len: usize, unread: Option<u8>) -> Result<(usize, usize)> {
        if unread.is_some() {
            self.input.unread_byte()?;
        }
        let end = self.input.tell()?;
        let start = end.saturating_sub(raw_len as u64);
        let start = usize::try_from(start).unwrap_or(usize::MAX);
        let end = usize::try_from(end).unwrap_or(usize::MAX);
        self.input.set_last_offset(start as u64);
        Ok((start, end))
    }
}

/// The direct value and parser side effects qpdf produces while reading one
/// file object body. The caller owns stream/endobj framing, just as
/// `QPDF::readObject` calls `QPDFParser::parse` before it reads the next
/// token (`libqpdf/QPDF.cc:1329-1355`).
#[derive(Debug)]
pub(crate) struct LiveParsedObject {
    pub(crate) value: ObjectHandle,
    pub(crate) parsed_offset: i64,
    /// The qpdf `InputSource::getLastOffset()` value after parsing this
    /// object. This is the parser token start, not the current cursor after
    /// the terminating delimiter has been unread.
    pub(crate) last_offset: usize,
    /// The qpdf `InputSource::tell()` position after parsing this object.
    /// This is where the public parse overload begins its trailing-data scan.
    pub(crate) next_offset: usize,
    /// `Some(endobj_offset)` when qpdf recovered an empty indirect-object
    /// body. It leaves that `endobj` unread and reports its offset in the
    /// enclosing `empty object treated as null` warning.
    pub(crate) empty: Option<u64>,
    pub(crate) diagnostics: Vec<ParserDiagnostic>,
}

/// Parse one file-object value from a live source. This is deliberately
/// handle-producing: nested indirect references go through `resolver` as
/// they are encountered and are not resolved or materialized during parsing.
pub(crate) fn parse_live_file_object<I: LiveInput>(
    input: &mut I,
    resolver: &mut dyn HandleResolver,
    sanity_checks: bool,
) -> Result<LiveParsedObject> {
    parse_live_file_object_with_context(input, resolver, true, None, sanity_checks)
}

/// Parse one file-object value with the optional document-specific string
/// decrypter qpdf supplies from `QPDF::readObject`.
pub(crate) fn parse_live_file_object_with_decrypter<I: LiveInput>(
    input: &mut I,
    resolver: &mut dyn HandleResolver,
    decrypter: Option<&mut dyn StringDecrypter>,
    sanity_checks: bool,
) -> Result<LiveParsedObject> {
    parse_live_file_object_with_context(input, resolver, true, decrypter, sanity_checks)
}

/// Parse one standalone object string through qpdf's parser entry point with
/// no owning document context, matching `QPDFObjectHandle::parse(string)`.
///
/// qpdf makes the absence of a `QPDF*` observable: a nested `N G R` is a
/// logic error instead of a detached reference, and a recoverable parser
/// warning terminates the explicit parse. It also accepts only C `isspace`
/// trailing bytes, not PDF comments.
///
/// qpdf correspondence: `QPDFObjectHandle::parse`
/// (`libqpdf/QPDFObjectHandle.cc:1672-1698`) and `QPDFParser::parseRemainder`
/// (`libqpdf/QPDFParser.cc:135-176`).
pub(crate) fn parse_explicit_object_handle(input: &[u8]) -> Result<ObjectHandle> {
    parse_explicit_object_handle_with_description(input, "")
}

/// Parse one standalone object string with qpdf's caller-supplied object
/// description. The description affects parser-created value descriptions;
/// recoverable warnings still become errors because there is no owning
/// document context.
pub(crate) fn parse_explicit_object_handle_with_description(
    input: &[u8],
    object_description: &str,
) -> Result<ObjectHandle> {
    let mut input_source = SliceLiveInput::new(input);
    let mut detached_handles = DetachedHandles {
        description_template: Some(Rc::new(
            format!("parsed object, {object_description} at offset $PO").into_bytes(),
        )),
        warning_object_description: Some(object_description.as_bytes().to_vec()),
    };
    let parsed = parse_live_file_object_with_context(
        &mut input_source,
        &mut detached_handles,
        false,
        None,
        false,
    )?;

    if let Some(error) = trailing_data_error(input, parsed.next_offset, parsed.last_offset) {
        return Err(error);
    }

    // qpdf's static `Parser::parse` returns null where the parser left the
    // object uninitialized (`QPDFParser.cc:51-66`).
    Ok(initialized_or_null(parsed.value))
}

/// Parse one object string with an owning document parser context. The caller
/// receives parser recovery diagnostics so the document owner can route them
/// through its qpdf warning sink after the input borrow is released.
pub(crate) fn parse_object_handle_with_context(
    input: &[u8],
    resolver: &mut dyn HandleResolver,
) -> Result<LiveParsedObject> {
    let mut input_source = SliceLiveInput::new(input);
    parse_live_file_object_with_context(&mut input_source, resolver, true, None, false)
}

/// qpdf's public parse overloads hand back `QPDF_Null` where the parser left
/// its result uninitialized (`QPDFParser.cc:51-66,98-120`).
pub(crate) fn initialized_or_null(value: ObjectHandle) -> ObjectHandle {
    if value.is_initialized() {
        value
    } else {
        ObjectHandle::null()
    }
}

fn is_c_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')
}

pub(crate) fn trailing_data_error(
    input: &[u8],
    next_offset: usize,
    last_offset: usize,
) -> Option<Error> {
    input
        .get(next_offset..)
        .filter(|trailing| trailing.iter().any(|byte| !is_c_whitespace(*byte)))
        .map(|_| {
            Error::parse(
                last_offset,
                "trailing data found parsing object from string",
            )
        })
}

fn parse_live_file_object_with_context<I: LiveInput>(
    input: &mut I,
    resolver: &mut dyn HandleResolver,
    has_context: bool,
    decrypter: Option<&mut dyn StringDecrypter>,
    sanity_checks: bool,
) -> Result<LiveParsedObject> {
    parse_live_object_with_context(
        input,
        resolver,
        has_context,
        decrypter,
        false,
        sanity_checks,
    )
}

/// Parse one content-stream object from a live source, sharing every recovery
/// budget and container-nesting rule with file-object parsing.
///
/// qpdf's `QPDFObjectHandle::parseContentStream_data` constructs a fresh
/// `QPDFParser(input, "content", tokenizer, nullptr, context)` per top-level
/// object and calls `parse(empty, true)`
/// (`libqpdf/QPDFObjectHandle.cc:1793-1812`) -- the same parser class used for
/// file objects, just with `content_stream=true`. This mirrors that:
/// content-stream diagnostics are always deferred to the caller (qpdf's own
/// `context->warn` still runs even for a detached fragment, since
/// `parseContentStream_data` never passes a null `context` for that reason),
/// so `has_context` is unconditionally `true` here regardless of whether the
/// caller-supplied [`HandleResolver`] carries a real document.
pub(crate) fn parse_live_content_stream_object<I: LiveInput>(
    input: &mut I,
    resolver: &mut dyn HandleResolver,
    sanity_checks: bool,
) -> Result<LiveParsedObject> {
    parse_live_object_with_context(input, resolver, true, None, true, sanity_checks)
}

fn parse_live_object_with_context<I: LiveInput>(
    input: &mut I,
    resolver: &mut dyn HandleResolver,
    has_context: bool,
    decrypter: Option<&mut dyn StringDecrypter>,
    content_stream: bool,
    sanity_checks: bool,
) -> Result<LiveParsedObject> {
    let mut tokens = LiveTokenSource::new(input);
    let mut parser = LiveFileParser {
        tokens: &mut tokens,
        resolver,
        integer_count: 0,
        integer_buffer: [None, None],
        diagnostics: Vec::new(),
        good_count: 0,
        bad_count: 0,
        max_bad_count: Limits::parser_max_errors(),
        empty: None,
        has_context,
        decrypter,
        content_stream,
        sanity_checks,
    };
    parser.parse()
}

/// qpdf's `Parser::Error` and the exceptions `Parser::parse` lets through
/// (`libqpdf/QPDFParser.cc:161-176`). `Abort` is the private `Error` that
/// gives up on the current object; `Fail` carries every other failure.
enum Interrupt {
    Abort,
    Fail(Error),
}

impl From<Error> for Interrupt {
    fn from(error: Error) -> Self {
        Self::Fail(error)
    }
}

type Flow<T> = std::result::Result<T, Interrupt>;

struct LiveFileParser<'tokens, 'input, 'decrypter, I: LiveInput> {
    tokens: &'tokens mut LiveTokenSource<'input, I>,
    resolver: &'tokens mut dyn HandleResolver,
    integer_count: usize,
    integer_buffer: [Option<PendingInteger>; 2],
    diagnostics: Vec<ParserDiagnostic>,
    /// qpdf's `good_count_` / `bad_count_` recovery guard
    /// (`libqpdf/qpdf/QPDFParser.hh:271-275`). These counters apply after the
    /// outer container has entered `parse_remainder`.
    good_count: usize,
    bad_count: usize,
    /// qpdf's `max_bad_count_{Limits::parser_max_errors()}`
    /// (`libqpdf/qpdf/QPDFParser.hh:273`): the per-parse error budget.
    max_bad_count: u32,
    /// qpdf's `empty_` (`libqpdf/qpdf/QPDFParser.hh`): set with the offset
    /// of the `endobj` (or content EOF) that made this object empty.
    empty: Option<u64>,
    has_context: bool,
    decrypter: Option<&'decrypter mut dyn StringDecrypter>,
    /// qpdf's `Parser` `content_stream` parameter
    /// (`libqpdf/QPDFParser.cc:192,252`): flips EOF, bare-word, and integer
    /// handling between file-object and content-stream grammar.
    content_stream: bool,
    /// qpdf's `sanity_checks_` (`libqpdf/QPDFParser.cc:118-133`): the caller
    /// is reading a damaged file, so a container whose nesting looks corrupt
    /// is given up instead of repaired.
    sanity_checks: bool,
}

/// qpdf's `QPDFParser::StackFrame` keeps incomplete containers on the heap,
/// letting `parse_remainder` advance through nested arrays and dictionaries
/// without growing the caller's native stack (`libqpdf/qpdf/QPDFParser.hh`).
enum LiveFrame {
    Array {
        values: Vec<ObjectHandle>,
        start: usize,
    },
    Dictionary {
        values: std::collections::BTreeMap<Vec<u8>, ObjectHandle>,
        orphan_values: Vec<ObjectHandle>,
        pending_key: Option<Vec<u8>>,
        contents: Option<(Vec<u8>, i64)>,
        start: usize,
        frame_offset: usize,
    },
}

impl LiveFrame {
    /// qpdf `frame_->olist.size()`: array elements, or the values of a
    /// dictionary that are still missing their keys.
    fn olist_len(&self) -> usize {
        match self {
            Self::Array { values, .. } => values.len(),
            Self::Dictionary { orphan_values, .. } => orphan_values.len(),
        }
    }

    /// qpdf `frame_->dict.size()`; arrays have an empty `dict`.
    fn dict_len(&self) -> usize {
        match self {
            Self::Array { .. } => 0,
            Self::Dictionary { values, .. } => values.len(),
        }
    }
}

impl<I: LiveInput> LiveFileParser<'_, '_, '_, I> {
    /// qpdf correspondence: `Parser::parse(bool content_stream)`
    /// (`libqpdf/QPDFParser.cc:161-176`) around `parse_first`.
    /// `QPDF::Doc::ParseGuard pg(context_)` in `parse_first` is a
    /// stack-local RAII object; `begin_parse`/`end_parse` bracket
    /// [`Self::parse_body`] the same way, since `Drop` cannot run fallibly in
    /// Rust and this method has several `?` exits.
    fn parse(&mut self) -> Result<LiveParsedObject> {
        self.resolver.begin_parse()?;
        let result = self.parse_body();
        self.resolver.end_parse();
        result
    }

    fn parse_body(&mut self) -> Result<LiveParsedObject> {
        let value = match self.parse_first() {
            Ok(value) => value,
            Err(Interrupt::Abort) => ObjectHandle::uninitialized(),
            // qpdf rethrows `QPDFExc` and `std::logic_error`, and turns any
            // other `std::exception` (a `std::runtime_error` such as an
            // integer conversion overflow) into a warning and an
            // uninitialized result (`QPDFParser.cc:165-175`).
            Err(Interrupt::Fail(Error::System(message))) => {
                let offset = self.tokens.last_offset();
                self.warn(
                    offset,
                    format!("treating object as null because of error during parsing: {message}"),
                )?;
                ObjectHandle::uninitialized()
            }
            Err(Interrupt::Fail(error)) => return Err(error),
        };
        let parsed_offset = if value.is_initialized() {
            value.get_parsed_offset()
        } else {
            NO_PARSED_OFFSET
        };
        let next_offset = usize::try_from(self.tokens.tell()?).unwrap_or(usize::MAX);
        Ok(LiveParsedObject {
            value,
            parsed_offset,
            last_offset: self.tokens.last_offset(),
            next_offset,
            empty: self.empty,
            diagnostics: std::mem::take(&mut self.diagnostics),
        })
    }

    /// qpdf `Parser::parse_first` (`libqpdf/QPDFParser.cc:179-273`). Every
    /// top-level token that cannot start an object leaves the result
    /// uninitialized.
    fn parse_first(&mut self) -> Flow<ObjectHandle> {
        // qpdf records `input_.tell()` before reading its first token,
        // deliberately including leading whitespace in a top-level scalar's
        // parsed offset.
        let start = self.tokens.tell()?;
        let start_offset = i64::try_from(start).unwrap_or(i64::MAX);
        let token = self.next_token()?;

        match token.token_type() {
            TokenType::Eof => {
                if self.content_stream {
                    // In content stream mode, leave the object uninitialized
                    // to indicate EOF.
                    self.empty = Some(token.start() as u64);
                    return Ok(ObjectHandle::uninitialized());
                }
                self.warn_last("unexpected EOF")?;
                Ok(ObjectHandle::uninitialized())
            }
            TokenType::Bad => Ok(ObjectHandle::uninitialized()),
            TokenType::BraceOpen | TokenType::BraceClose => {
                self.warn_last("treating unexpected brace token as null")?;
                Ok(ObjectHandle::uninitialized())
            }
            TokenType::ArrayClose => {
                self.warn_last("treating unexpected array close token as null")?;
                Ok(ObjectHandle::uninitialized())
            }
            TokenType::DictClose => {
                self.warn_last("unexpected dictionary close token")?;
                Ok(ObjectHandle::uninitialized())
            }
            TokenType::ArrayOpen | TokenType::DictOpen => {
                let mut frames = Vec::new();
                Self::push_frame(&mut frames, &token);
                self.parse_remainder(&mut frames)
            }
            TokenType::Word if !self.content_stream && token.is_word_value(b"endobj") => {
                // qpdf treats an empty object as null without moving past the
                // `endobj` (`QPDFParser.cc:247-258`).
                self.empty = Some(token.start() as u64);
                self.tokens.seek(token.start() as u64)?;
                self.warn_last("empty object treated as null")?;
                Ok(ObjectHandle::uninitialized())
            }
            TokenType::Word if !self.content_stream => {
                self.warn_last("unknown token while reading object; treating as string")?;
                let LiveToken::Owned(token) = token else {
                    unreachable!("words are owned tokenizer tokens"); // cov:ignore: TokenType::Word is represented only by owned tokenizer tokens
                };
                Ok(self.direct_at(ObjectValue::String(token.value), start_offset))
            }
            TokenType::Space | TokenType::Comment | TokenType::InlineImage => {
                // cov:ignore-start: the live file-object tokenizer excludes ignorable and inline-image tokens.
                self.warn_last("treating unknown token type as null while reading object")?;
                Ok(ObjectHandle::uninitialized())
                // cov:ignore-end
            }
            _ => Ok(self.scalar(token, start_offset)?),
        }
    }

    /// Mirrors qpdf's iterative `Parser::parse_remainder`
    /// (`libqpdf/QPDFParser.cc:276-520`): each token updates the top
    /// heap-owned frame, while a completed frame is popped and supplied to
    /// its parent rather than returned through recursive calls.
    fn parse_remainder(&mut self, frames: &mut Vec<LiveFrame>) -> Flow<ObjectHandle> {
        self.bad_count = 0;
        loop {
            let token = self.next_token()?;
            self.good_count += 1;

            if !self.content_stream {
                match &token {
                    LiveToken::Integer { value, start, .. } => {
                        self.buffer_integer(
                            PendingInteger {
                                value: *value,
                                start: *start,
                            },
                            frames,
                        )?; // cov:ignore: llvm-cov attributes this multiline call terminator to the defensive error edge; the integer-ring success path is covered above
                        continue;
                    }
                    LiveToken::Owned(token)
                        if self.integer_count >= 2 && token.is_word_value(b"R") =>
                    {
                        self.finish_integer_reference(frames)?;
                        continue;
                    }
                    _ => {}
                }
                if self.integer_count != 0 {
                    self.flush_integer_buffer(frames)?;
                }
            }

            match token.token_type() {
                TokenType::Eof => {
                    self.warn_last("parse error while reading object")?;
                    if !self.content_stream {
                        self.warn_last("unexpected EOF")?;
                    }
                    return Ok(ObjectHandle::uninitialized());
                }
                TokenType::Bad => {
                    self.check_too_many_bad_tokens(frames)?;
                    self.add_null(frames)?;
                }
                TokenType::BraceOpen | TokenType::BraceClose => {
                    self.add_bad_null(frames, "treating unexpected brace token as null")?;
                }
                TokenType::ArrayClose => {
                    if matches!(frames.last(), Some(LiveFrame::Array { .. })) {
                        let frame = frames.pop().expect("array frame is present");
                        let value = self.finish_array(frame);
                        if frames.is_empty() {
                            return Ok(value);
                        }
                        self.add_to_top_frame(frames, value)?;
                    } else if self.sanity_checks {
                        // During sanity checks, assume nesting of containers is
                        // corrupt and the object is unusable.
                        self.warn_last(
                            "unexpected array close token; giving up on reading object",
                        )?;
                        return Ok(ObjectHandle::uninitialized());
                    } else {
                        self.add_bad_null(frames, "treating unexpected array close token as null")?;
                    }
                }
                TokenType::DictClose => {
                    if matches!(frames.last(), Some(LiveFrame::Dictionary { .. })) {
                        let frame = frames.pop().expect("dictionary frame is present");
                        let value = self.finish_dictionary(frame)?;
                        if frames.is_empty() {
                            return Ok(value);
                        }
                        self.add_to_top_frame(frames, value)?;
                    } else if self.sanity_checks {
                        self.warn_last(
                            "unexpected dictionary close token; giving up on reading object",
                        )?;
                        return Ok(ObjectHandle::uninitialized());
                    } else {
                        self.add_bad_null(frames, "unexpected dictionary close token")?;
                    }
                }
                TokenType::ArrayOpen | TokenType::DictOpen => {
                    if frames.len() > Limits::parser_max_nesting() as usize {
                        return Err(self.limits_error(
                            "parser-max-nesting",
                            "ignoring excessively deeply nested data structure",
                        ));
                    }
                    Self::push_frame(frames, &token);
                }
                TokenType::Null => self.add_null(frames)?,
                TokenType::Name => {
                    if let Some(LiveFrame::Dictionary { pending_key, .. }) = frames.last_mut() {
                        if pending_key.is_none() {
                            // qpdf keeps dictionary keys as canonical name
                            // strings, including `/` and tokenizer-decoded
                            // `#xx` bytes (`QPDFTokenizer.cc:317-320,430-445`).
                            let LiveToken::Owned(token) = token else {
                                // cov:ignore-start: TokenType::Name is represented only by owned tokenizer tokens.
                                unreachable!("integer tokens cannot be dictionary names");
                                // cov:ignore-end
                            };
                            *pending_key = Some(token.value);
                            continue;
                        }
                    }
                    self.add_scalar(frames, token)?;
                }
                TokenType::Word if !self.content_stream => {
                    if self.sanity_checks {
                        if token.is_word_value(b"endobj") || token.is_word_value(b"endstream") {
                            // During sanity checks, assume an unexpected endobj
                            // or endstream indicates that we are parsing past
                            // the end of the object.
                            self.warn_last(
                                "unexpected 'endobj' or 'endstream' while reading object; giving up on reading object",
                            )?;
                            return Ok(ObjectHandle::uninitialized());
                        }
                        self.add_bad_null(
                            frames,
                            "unknown token while reading object; treating as null",
                        )?;
                        continue;
                    }
                    self.warn_last("unknown token while reading object; treating as string")?;
                    self.check_too_many_bad_tokens(frames)?;
                    self.add_scalar(frames, token)?;
                }
                // cov:ignore-start: the live file-object tokenizer excludes ignorable and inline-image tokens.
                TokenType::Space | TokenType::Comment | TokenType::InlineImage => {
                    self.add_bad_null(
                        frames,
                        "treating unknown token type as null while reading object",
                    )?;
                } // cov:ignore-end
                _ => {
                    self.capture_raw_signature_contents(frames, &token);
                    self.add_scalar(frames, token)?;
                }
            }
        }
    }

    fn buffer_integer(&mut self, integer: PendingInteger, frames: &mut [LiveFrame]) -> Result<()> {
        self.integer_count = self.integer_count.saturating_add(1);
        let index = self.integer_count % 2;
        if self.integer_count > 2 {
            let oldest = self.integer_buffer[index]
                .take()
                .expect("qpdf integer ring contains the oldest candidate");
            self.add_pending_integer(oldest, frames)?;
        }
        self.integer_buffer[index] = Some(integer);
        Ok(())
    }

    fn flush_integer_buffer(&mut self, frames: &mut [LiveFrame]) -> Result<()> {
        if self.integer_count == 0 {
            return Ok(()); // cov:ignore: parse_remainder calls this helper only after it observes a non-empty qpdf integer candidate ring
        }
        if self.integer_count == 1 {
            let integer = self.integer_buffer[1]
                .take()
                .expect("qpdf integer ring contains one candidate");
            self.add_pending_integer(integer, frames)?;
        } else {
            let first_index = if self.integer_count == 2 {
                1
            } else {
                (self.integer_count + 1) % 2
            };
            let second_index = self.integer_count % 2;
            let first = self.integer_buffer[first_index]
                .take()
                .expect("qpdf integer ring contains the first pending value");
            let second = self.integer_buffer[second_index]
                .take()
                .expect("qpdf integer ring contains the second pending value");
            self.add_pending_integer(first, frames)?;
            self.add_pending_integer(second, frames)?;
        }
        self.integer_count = 0;
        Ok(())
    }

    /// qpdf `Parser::add_int`: buffered integers bypass `add_scalar`'s
    /// container-size check.
    fn add_pending_integer(
        &mut self,
        integer: PendingInteger,
        frames: &mut [LiveFrame],
    ) -> Result<()> {
        let value = self.direct(ObjectValue::Integer(integer.value), integer.start);
        self.add_to_top_frame(frames, value)
    }

    fn finish_integer_reference(&mut self, frames: &mut [LiveFrame]) -> Flow<()> {
        let first_index = if self.integer_count == 2 {
            1
        } else {
            (self.integer_count + 1) % 2
        };
        let second_index = self.integer_count % 2;
        let first = self.integer_buffer[first_index]
            .take()
            .expect("qpdf integer ring contains the reference number");
        let second = self.integer_buffer[second_index]
            .take()
            .expect("qpdf integer ring contains the reference generation");

        if !self.has_context {
            return Err(Error::Internal(
                "Parser::parse called without context on an object with indirect references".into(),
            )
            .into());
        }
        let number = qpdf_int(first.value)?;
        let generation = qpdf_int(second.value)?;
        if number >= 1 && (0..65535).contains(&generation) {
            let value = self.resolver.indirect_handle_at(
                ObjectRef::new(number as u32, generation as u16),
                first.start as i64,
            );
            self.add_to_top_frame(frames, value)?;
        } else {
            self.add_bad_null(
                frames,
                format!("treating bad indirect reference ({number} {generation} R) as null"),
            )?; // cov:ignore: without a context the logic error above fires first, so this warning cannot fail
        }
        self.integer_count = 0;
        Ok(())
    }

    fn push_frame(frames: &mut Vec<LiveFrame>, token: &LiveToken) {
        match token.token_type() {
            TokenType::ArrayOpen => frames.push(LiveFrame::Array {
                values: Vec::new(),
                start: token.start(),
            }),
            TokenType::DictOpen => frames.push(LiveFrame::Dictionary {
                values: std::collections::BTreeMap::new(),
                orphan_values: Vec::new(),
                pending_key: None,
                contents: None,
                start: token.start(),
                frame_offset: token.end(),
            }),
            _ => unreachable!("only container tokens create live parser frames"), // cov:ignore: callers dispatch only opening container tokens
        }
    }

    fn add_to_top_frame(&mut self, frames: &mut [LiveFrame], value: ObjectHandle) -> Result<()> {
        let frame = frames.last_mut().expect("live parser has an open frame");
        self.add_to_frame(frame, value)
    }

    /// qpdf `Parser::add_null`.
    fn add_null(&mut self, frames: &mut [LiveFrame]) -> Result<()> {
        self.add_to_top_frame(frames, ObjectHandle::null())
    }

    /// qpdf `Parser::add_bad_null`: warn, charge the error budget, and add a
    /// null in place of the bad token.
    fn add_bad_null(&mut self, frames: &mut [LiveFrame], message: impl AsRef<[u8]>) -> Flow<()> {
        self.warn_last(message)?;
        self.check_too_many_bad_tokens(frames)?;
        self.add_null(frames)?;
        Ok(())
    }

    /// qpdf `Parser::add_scalar`: a container that has reached qpdf's size
    /// limit stops accepting scalars, and the next check gives up on it.
    fn add_scalar(&mut self, frames: &mut [LiveFrame], token: LiveToken) -> Flow<()> {
        let limit =
            Limits::parser_max_container_size(self.bad_count != 0 || self.sanity_checks) as usize;
        let frame = frames.last().expect("live parser has an open frame");
        if frame.olist_len() >= limit || frame.dict_len() >= limit {
            self.max_bad_count = 1;
            // Always gives up: the container check comes first.
            self.check_too_many_bad_tokens(frames)?;
        }
        let start = token.start();
        let value = self.scalar(token, start as i64)?;
        self.add_to_top_frame(frames, value)?;
        Ok(())
    }

    fn capture_raw_signature_contents(&self, frames: &mut [LiveFrame], token: &LiveToken) {
        let LiveToken::Owned(token) = token else {
            return;
        };
        if self.decrypter.is_none() || token.token_type != TokenType::String {
            return;
        }

        let Some(LiveFrame::Dictionary {
            pending_key,
            contents,
            ..
        }) = frames.last_mut()
        else {
            return;
        };
        if pending_key.as_deref() == Some(b"/Contents") {
            *contents = Some((token.value.clone(), token.start as i64));
        }
    }

    fn add_to_frame(&mut self, frame: &mut LiveFrame, value: ObjectHandle) -> Result<()> {
        match frame {
            LiveFrame::Array { values, .. } => values.push(value),
            LiveFrame::Dictionary {
                values,
                orphan_values,
                pending_key,
                frame_offset,
                ..
            } => {
                if let Some(key) = pending_key.take() {
                    Self::insert_dictionary_value(values, key, value, *frame_offset, self)?;
                } else {
                    orphan_values.push(value);
                }
            }
        }
        Ok(())
    }

    fn finish_array(&mut self, frame: LiveFrame) -> ObjectHandle {
        let LiveFrame::Array { values, start } = frame else {
            unreachable!("array close can only complete an array frame"); // cov:ignore: close dispatch checked the frame variant
        };
        self.direct(ObjectValue::Array(values), start)
    }

    fn finish_dictionary(&mut self, frame: LiveFrame) -> Result<ObjectHandle> {
        let LiveFrame::Dictionary {
            mut values,
            orphan_values,
            pending_key,
            contents,
            start,
            frame_offset,
        } = frame
        else {
            unreachable!("dictionary frame required"); // cov:ignore: close dispatch checked the frame variant
        };

        if let Some(key) = pending_key {
            self.warn(
                frame_offset,
                "dictionary ended prematurely; using null as value for last key",
            )?;
            // qpdf assigns this recovery value directly instead of routing it
            // through `add`, so a duplicate final key has no duplicate warning.
            values.insert(key, ObjectHandle::null());
        }

        if !orphan_values.is_empty() {
            if self.sanity_checks {
                self.warn(
                    frame_offset,
                    "expected dictionary keys but found non-name objects; ignoring",
                )?;
            } else {
                self.fix_missing_keys(&mut values, orphan_values, frame_offset)?;
            }
        }

        let restore_signature_contents = if contents.is_some() {
            let is_signature = values
                .get(b"/Type".as_slice())
                .map(|value| value.try_is_name_and_equals(b"Sig"))
                .transpose()?
                .unwrap_or(false);
            let has_byte_range = values.contains_key(b"/ByteRange".as_slice());
            let has_string_contents = if is_signature && has_byte_range {
                values
                    .get(b"/Contents".as_slice())
                    .map(ObjectHandle::try_is_string)
                    .transpose()?
                    .unwrap_or(false)
            } else {
                false
            };
            is_signature && has_byte_range && has_string_contents
        } else {
            false
        };
        if restore_signature_contents {
            if let Some((raw_contents, offset)) = contents {
                let contents = self.direct_at(ObjectValue::String(raw_contents), offset);
                values.insert(b"/Contents".to_vec(), contents);
            }
        }

        Ok(self.direct(ObjectValue::Dictionary(values), start))
    }

    /// qpdf `Parser::fix_missing_keys` (`libqpdf/QPDFParser.cc:588-611`).
    fn fix_missing_keys(
        &mut self,
        values: &mut std::collections::BTreeMap<Vec<u8>, ObjectHandle>,
        orphan_values: Vec<ObjectHandle>,
        frame_offset: usize,
    ) -> Result<()> {
        let orphan_names: std::collections::BTreeSet<Vec<u8>> = orphan_values
            .iter()
            .filter_map(ObjectHandle::peek_as_name)
            .map(|name| {
                let mut key = Vec::with_capacity(name.len() + 1);
                key.push(b'/');
                key.extend(name);
                key
            })
            .collect();
        let mut fake = 1;
        for value in orphan_values {
            let key = loop {
                let candidate = format!("/QPDFFake{fake}").into_bytes();
                fake += 1;
                if !values.contains_key(&candidate) && !orphan_names.contains(&candidate) {
                    break candidate;
                }
            };
            let mut message =
                b"expected dictionary key but found non-name object; inserting key ".to_vec();
            message.extend_from_slice(key.as_slice());
            self.warn(frame_offset, message)?;
            values.insert(key, value);
        }
        Ok(())
    }

    /// Build the scalar qpdf's `with_description`/`add_scalar` create for a
    /// well-formed scalar token.
    fn scalar(&mut self, token: LiveToken, scalar_offset: i64) -> Result<ObjectHandle> {
        match token {
            LiveToken::Integer { value, .. } => {
                Ok(self.direct_at(ObjectValue::Integer(value), scalar_offset))
            }
            LiveToken::Bool { value, .. } => {
                Ok(self.direct_at(ObjectValue::Boolean(value), scalar_offset))
            }
            LiveToken::Simple {
                token_type,
                start,
                end,
            } => {
                if token_type == TokenType::Null {
                    return Ok(ObjectHandle::null());
                }
                // cov:ignore-start: delimiter and EOF tokens are dispatched before scalar()
                self.owned_scalar(
                    Token::from_parts(token_type, Vec::new(), Vec::new(), None, start..end),
                    scalar_offset,
                )
                // cov:ignore-end
            }
            LiveToken::Owned(token) => self.owned_scalar(token, scalar_offset),
        }
    }

    fn owned_scalar(&mut self, token: Token, scalar_offset: i64) -> Result<ObjectHandle> {
        match token.token_type {
            TokenType::Name => {
                let mut value = token.value;
                if !value.is_empty() {
                    value.copy_within(1.., 0);
                    value.pop();
                }
                Ok(self.direct_at(ObjectValue::Name(value), scalar_offset))
            }
            TokenType::String => {
                let mut value = token.value;
                if let Some(decrypter) = self.decrypter.as_deref_mut() {
                    decrypter.decrypt_string(&mut value)?;
                }
                Ok(self.direct_at(ObjectValue::String(value), scalar_offset))
            }
            TokenType::Bool => {
                Ok(self.direct_at(ObjectValue::Boolean(token.value == b"true"), scalar_offset))
            }
            // qpdf gives parsed null no description, so its parsed offset is
            // always -1.
            TokenType::Null => Ok(ObjectHandle::null()),
            TokenType::Real => Ok(self.direct_at(ObjectValue::Real(token.value), scalar_offset)),
            // A bare word reaches here as a content-stream operator, or as
            // the string qpdf makes of an unknown file-object word.
            TokenType::Word if self.content_stream => {
                Ok(self.direct_at(ObjectValue::Operator(token.value), scalar_offset))
            }
            TokenType::Word => Ok(self.direct_at(ObjectValue::String(token.value), scalar_offset)),
            // cov:ignore-start: callers dispatch every other token type before building a scalar
            _ => unreachable!("only scalar tokens are built into scalars"),
            // cov:ignore-end
        }
    }

    fn insert_dictionary_value(
        values: &mut std::collections::BTreeMap<Vec<u8>, ObjectHandle>,
        key: Vec<u8>,
        value: ObjectHandle,
        offset: usize,
        parser: &mut Self,
    ) -> Result<()> {
        if values.insert(key.clone(), value).is_some() {
            let mut message = b"dictionary has duplicated key ".to_vec();
            message.extend_from_slice(key.as_slice());
            message.extend_from_slice(b"; last occurrence overrides earlier ones");
            parser.warn(offset, message)?;
        }
        Ok(())
    }

    fn direct(&mut self, value: ObjectValue, offset: usize) -> ObjectHandle {
        self.direct_at(value, i64::try_from(offset).unwrap_or(i64::MAX))
    }

    fn direct_at(&mut self, value: ObjectValue, offset: i64) -> ObjectHandle {
        self.resolver.direct_handle_at(value, offset)
    }

    fn next_token(&mut self) -> Result<LiveToken> {
        let mut token = self.tokens.next_live_token()?;
        // qpdf reports a tokenizer error when it reads the physical token
        // (`QPDFParser.cc:202-204,287-289`). Consume that one-shot diagnostic
        // before the parser dispatches the token.
        if let LiveToken::Owned(token) = &mut token {
            if let Some(message) = token.error_message.take() {
                self.warn(token.start, message)?;
            }
        }
        Ok(token)
    }

    /// qpdf `Parser::check_too_many_bad_tokens`
    /// (`libqpdf/QPDFParser.cc:614-645`). The caller has already emitted the
    /// token-specific warning; this may give up on the whole object.
    fn check_too_many_bad_tokens(&mut self, frames: &[LiveFrame]) -> Flow<()> {
        let frame = frames.last().expect("live parser has an open frame");
        let limit = Limits::parser_max_container_size(self.bad_count != 0 || self.sanity_checks);
        if frame.olist_len() >= limit as usize || frame.dict_len() >= limit as usize {
            if self.bad_count != 0 {
                return Err(self.limits_error(
                    "parser-max-container-size-damaged",
                    &format!(
                        "encountered errors while parsing an array or dictionary with more than {limit} elements; giving up on reading object"
                    ),
                ));
            }
            return Err(self.limits_error(
                "parser-max-container-size",
                &format!(
                    "encountered an array or dictionary with more than {limit} elements during xref recovery; giving up on reading object"
                ),
            ));
        }
        // qpdf `if (max_bad_count_ && --max_bad_count_ == 0)`.
        let exhausted = self.max_bad_count != 0 && {
            self.max_bad_count -= 1;
            self.max_bad_count == 0
        };
        if exhausted {
            return Err(self.limits_error(
                "parser-max-errors",
                "too many errors during parsing; treating object as null",
            ));
        }
        if self.good_count > 4 {
            self.good_count = 0;
            self.bad_count = 1;
            return Ok(());
        }
        self.bad_count += 1;
        let is_array = matches!(frame, LiveFrame::Array { .. });
        if self.bad_count > 5 || (!is_array && (self.max_bad_count as usize) < frame.olist_len()) {
            // Give up after 5 errors in close proximity or if the number of
            // missing dictionary keys exceeds the remaining number of
            // allowable total errors.
            self.warn_last("too many errors; giving up on reading object")?;
            return Err(Interrupt::Abort);
        }
        self.good_count = 0;
        Ok(())
    }

    /// qpdf `Parser::limits_error` (`libqpdf/QPDFParser.cc:648-653`).
    fn limits_error(&mut self, limit: &str, message: &str) -> Interrupt {
        Limits::error();
        match self.warn_last(format!("limits error({limit}): {message}")) {
            Ok(()) => Interrupt::Abort,
            Err(error) => Interrupt::Fail(error),
        }
    }

    /// qpdf `Parser::warn(std::string const&)`: the offset is the input's
    /// last token offset.
    fn warn_last(&mut self, message: impl AsRef<[u8]>) -> Result<()> {
        let offset = self.tokens.last_offset();
        self.warn(offset, message)
    }

    fn warn(&mut self, offset: usize, message: impl AsRef<[u8]>) -> Result<()> {
        let message = message.as_ref().to_vec();
        if !self.has_context {
            return Err(Error::Exc(Exc::new(
                ErrorCode::DamagedPdf,
                b"parsed object",
                self.resolver
                    .contextless_warning_object_description()
                    .unwrap_or_default(),
                i64::try_from(offset).unwrap_or(i64::MAX),
                message,
            )));
        }
        self.diagnostics.push(ParserDiagnostic {
            relative_offset: offset,
            message,
        });
        Ok(())
    }
}

// The deepest container nesting the parser accepts with qpdf's default
// limits: its `stack_.size() > max_nesting` check (`QPDFParser.cc:445-449`)
// rejects the container that would open below `parser_max_nesting` (default
// 499) others. Without this bound, deeply nested input recurses until the
// stack overflows (the qpdf CVE-2018-9918 class of denial of service).
#[cfg(test)]
pub(crate) const MAX_PARSE_DEPTH: usize = 499 + 1;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ParserDiagnostic {
    pub(crate) relative_offset: usize,
    pub(crate) message: Vec<u8>,
}

/// Handle-producing direct-object parse with the parser diagnostics retained.
pub(crate) fn parse_qpdf_direct_object_handle_with_diagnostics(
    input: &[u8],
    base_offset: i64,
    top_level_offset: Option<i64>,
    resolver: &mut dyn HandleResolver,
) -> Result<(ObjectValue, i64, Vec<ParserDiagnostic>)> {
    let mut input_source = SliceLiveInput::new(input);
    let mut rebasing_resolver = OffsetHandleResolver {
        resolver,
        base_offset,
        top_level_offset,
    };
    // qpdf parses object-stream members without sanity checks
    // (`QPDFParser.cc:139-154`).
    let parsed = parse_live_file_object(&mut input_source, &mut rebasing_resolver, false)?;
    if !parsed.value.is_initialized() {
        return Ok((ObjectValue::Null, NO_PARSED_OFFSET, parsed.diagnostics));
    }
    let value = parsed
        .value
        .into_direct_value()
        .expect("the live parser returns a direct top-level value");
    Ok((value.0, value.1, parsed.diagnostics))
}

/// Handle-native counterpart for an indirect file-object body. The caller
/// retains the cursor span needed to frame a possible stream.
#[derive(Debug)]
pub(crate) struct ParsedFileObjectHandle {
    pub(crate) value: ObjectHandle,
    pub(crate) next_offset: usize,
    pub(crate) diagnostics: Vec<ParserDiagnostic>,
}

pub(crate) fn parse_qpdf_file_object_handle_with_diagnostics(
    input: &[u8],
    base_offset: i64,
    top_level_offset: Option<i64>,
    resolver: &mut dyn HandleResolver,
    sanity_checks: bool,
) -> Result<ParsedFileObjectHandle> {
    let mut input_source = SliceLiveInput::new(input);
    let mut rebasing_resolver = OffsetHandleResolver {
        resolver,
        base_offset,
        top_level_offset,
    };
    let parsed = parse_live_file_object(&mut input_source, &mut rebasing_resolver, sanity_checks)?;
    Ok(ParsedFileObjectHandle {
        value: parsed.value,
        next_offset: input_source.position(),
        diagnostics: parsed.diagnostics,
    })
}

struct OffsetHandleResolver<'a> {
    resolver: &'a mut dyn HandleResolver,
    base_offset: i64,
    top_level_offset: Option<i64>,
}

impl HandleResolver for OffsetHandleResolver<'_> {
    fn indirect_handle(&mut self, object_ref: ObjectRef) -> ObjectHandle {
        self.resolver.indirect_handle(object_ref)
    }

    fn indirect_handle_at(&mut self, object_ref: ObjectRef, offset: i64) -> ObjectHandle {
        let offset = if self.top_level_offset.is_some() && offset == 0 {
            self.top_level_offset.unwrap_or(offset)
        } else {
            self.base_offset.saturating_add(offset)
        };
        self.resolver.indirect_handle_at(object_ref, offset)
    }

    fn direct_handle(&mut self, value: ObjectValue) -> ObjectHandle {
        self.resolver.direct_handle(value)
    }

    fn direct_handle_at(&mut self, value: ObjectValue, offset: i64) -> ObjectHandle {
        let offset = if self.top_level_offset.is_some() && offset == 0 {
            self.top_level_offset.unwrap_or(offset)
        } else {
            self.base_offset.saturating_add(offset)
        };
        self.resolver.direct_handle_at(value, offset)
    }

    fn description_template(&self) -> Option<Rc<Vec<u8>>> {
        self.resolver.description_template()
    }

    fn begin_parse(&self) -> Result<()> {
        // Forward the guard like every other method: this adapter only rebases
        // offsets. Falling back to the no-op default would drop the guard for
        // the one route that reaches the parser through it -- ObjStm member
        // parsing -- where qpdf does hold it, since `QPDF::readObjectInStream`
        // passes `this` as the parser's context (`libqpdf/QPDF.cc:1459`).
        self.resolver.begin_parse()
    }

    fn end_parse(&self) {
        self.resolver.end_parse();
    }
}

/// Handle-native counterpart of qpdf's content callback parser.
///
/// The ordinary `Parser` remains the compatibility surface for existing raw
/// content consumers. This parser shares the same tokenizer, recovery counters,
/// and content grammar but builds `ObjectHandle` values directly, so the
/// ObjectHandle entry points never round-trip through the legacy `Object` tree.
/// The [`HandleResolver`] shared by every content-stream object parse
/// ([`parse_live_content_stream_object`]).
///
/// Content-stream operands are never indirect references (qpdf's
/// content-stream branch always emits a scalar for an integer token,
/// `QPDFParser.cc:313-320`), so [`Self::indirect_handle`] is unreachable; the
/// weak resolver exists only so parsed values carry the same document
/// identity/description context as file objects
/// (`libqpdf/qpdf/QPDFObject_private.hh:79-91`).
pub(crate) struct ContentHandleResolver {
    resolver: Option<Weak<dyn DocumentResolver>>,
}

impl ContentHandleResolver {
    pub(crate) fn new(context: Option<Rc<dyn DocumentResolver>>) -> Self {
        Self {
            resolver: context.as_ref().map(Rc::downgrade),
        }
    }
}

impl HandleResolver for ContentHandleResolver {
    // cov:ignore-start: content-stream integers always short-circuit to a
    // scalar before any ref lookahead (QPDFParser.cc:313-320), so this trait
    // method required by `HandleResolver` is never actually invoked.
    fn indirect_handle(&mut self, _object_ref: ObjectRef) -> ObjectHandle {
        unreachable!(
            "content-stream mode never buffers an integer as a reference candidate (QPDFParser.cc:313-320)"
        )
    }
    // cov:ignore-end

    fn direct_handle(&mut self, value: ObjectValue) -> ObjectHandle {
        match &self.resolver {
            Some(resolver) => {
                ObjectHandle::from_parsed_value_with_resolver(value, resolver.clone())
            }
            None => ObjectHandle::from_value(value),
        }
    }
}

/// Parse qpdf's `QUtil::string_to_ll` integer-token boundary
/// (`QPDFParser.cc:151-157,314-319`; `QUtil.cc:373-385`). An i64 overflow is
/// a runtime error, not a damaged-PDF parser error, so the resolver can apply
/// `QPDF::resolve`'s `std::exception` warning reframe.
#[cfg(test)]
fn parse_integer_token(token: &Token) -> Result<i64> {
    let text = std::str::from_utf8(&token.value)
        .map_err(|_| Error::parse(token.start, "invalid integer"))?;
    match text.parse::<i64>() {
        Ok(value) => Ok(value),
        Err(error)
            if matches!(
                error.kind(),
                std::num::IntErrorKind::PosOverflow | std::num::IntErrorKind::NegOverflow
            ) =>
        {
            Err(Error::System(format!(
                "overflow/underflow converting {text} to 64-bit integer"
            )))
        }
        Err(_) => Err(Error::parse(token.start, "invalid integer")),
    }
}

/// qpdf converts indirect-reference components from its `long long` token
/// buffer to signed `int` before testing whether the object/generation pair
/// is valid (`QPDFParser.cc:325-326`). `QIntC::to_int` throws
/// `std::range_error`, a `std::runtime_error` that `Parser::parse` turns into
/// a warning (`QIntC.hh:87-108`).
fn qpdf_int(value: i64) -> Result<i32> {
    i32::try_from(value).map_err(|_| {
        Error::System(format!(
            "integer out of range converting {value} from a 8-byte signed type to a 4-byte signed type"
        ))
    })
}

#[cfg(test)]
mod live_input_tests {
    #[test]
    fn live_parser_keeps_qpdf_integer_candidates_in_parser_state() {
        let source = include_str!("parser.rs").replace("\r\n", "\n");
        let start = source
            .find("struct LiveFileParser")
            .expect("live parser state");
        let end = start
            + source[start..]
                .find("\n}\n\n/// qpdf's `QPDFParser::StackFrame`")
                .expect("live parser state end");
        let body = &source[start..end];
        assert!(
            body.contains("integer_count"),
            "live parser must retain qpdf's fixed integer candidate state"
        );
    }

    #[test]
    fn dictionary_key_installation_moves_the_owned_token_value() {
        let source = include_str!("parser.rs");
        let start = source
            .find("fn parse_remainder")
            .expect("live parser remainder");
        let end = start
            + source[start..]
                .find("\n    fn buffer_integer")
                .expect("live parser remainder end");
        let body = &source[start..end];
        assert!(
            body.contains("pending_key = Some(token.value)"),
            "dictionary frames must take ownership of the tokenizer key"
        );
        assert!(
            !body.contains("pending_key = Some(token.value.clone())"),
            "dictionary frames must not copy an already-owned key"
        );
    }

    use super::{
        parse_integer_token, parse_live_file_object, parse_live_file_object_with_decrypter,
        HandleResolver, LiveFileParser, LiveFrame, LiveInput, LiveParsedObject, LiveTokenSource,
        OffsetHandleResolver, SliceLiveInput, StringDecrypter, MAX_PARSE_DEPTH,
    };
    use crate::object_handle::{DocumentResolver, ObjectHandle, ObjectValue};
    use crate::tokenizer::{Token, TokenType};
    use crate::{Error, Exc, ObjectRef, Result};
    use std::cell::{Cell, RefCell};
    use std::rc::{Rc, Weak};

    struct CountingInput {
        bytes: &'static [u8],
        position: usize,
        reads: Vec<usize>,
    }

    impl CountingInput {
        fn new(bytes: &'static [u8]) -> Self {
            Self {
                bytes,
                position: 0,
                reads: vec![0; bytes.len()],
            }
        }
    }

    impl LiveInput for CountingInput {
        fn tell(&mut self) -> Result<u64> {
            Ok(self.position as u64)
        }

        fn seek(&mut self, offset: u64) -> Result<()> {
            self.position = usize::try_from(offset).expect("test offsets fit usize");
            Ok(())
        }

        fn read_byte(&mut self) -> Result<Option<u8>> {
            let Some(&byte) = self.bytes.get(self.position) else {
                return Ok(None);
            };
            self.reads[self.position] += 1;
            self.position += 1;
            Ok(Some(byte))
        }

        fn unread_byte(&mut self) -> Result<()> {
            self.position = self
                .position
                .checked_sub(1)
                .expect("only unread a byte just read");
            Ok(())
        }
    }

    struct NullResolver;

    impl HandleResolver for NullResolver {
        fn indirect_handle(&mut self, object_ref: ObjectRef) -> ObjectHandle {
            ObjectHandle::new_indirect_unresolved(object_ref, -1)
        }
    }

    /// Records `begin_parse`/`end_parse` call order so tests can pin
    /// `LiveFileParser::parse`'s guard-bracketing contract without depending
    /// on `reader::resolver::ResolverHandle`'s specific re-entrancy check.
    struct GuardSpyResolver {
        events: RefCell<Vec<&'static str>>,
        reject_entry: bool,
    }

    impl HandleResolver for GuardSpyResolver {
        fn indirect_handle(&mut self, object_ref: ObjectRef) -> ObjectHandle {
            ObjectHandle::new_indirect_unresolved(object_ref, -1)
        }

        fn begin_parse(&self) -> Result<()> {
            self.events.borrow_mut().push("begin");
            if self.reject_entry {
                return Err(Error::Internal("test: re-entrant parse rejected".into()));
            }
            Ok(())
        }

        fn end_parse(&self) {
            self.events.borrow_mut().push("end");
        }
    }

    struct ContextualResolver {
        resolver: Weak<dyn DocumentResolver>,
    }

    impl HandleResolver for ContextualResolver {
        fn indirect_handle(&mut self, object_ref: ObjectRef) -> ObjectHandle {
            ObjectHandle::new_indirect_unresolved(object_ref, -1)
        }

        fn direct_handle(&mut self, value: ObjectValue) -> ObjectHandle {
            ObjectHandle::from_value_with_resolver(value, self.resolver.clone())
        }
    }

    struct SignatureProbeDocument {
        calls: RefCell<Vec<ObjectRef>>,
        parse_active: Rc<Cell<bool>>,
    }

    impl DocumentResolver for SignatureProbeDocument {
        fn resolve_indirect(&self, object_ref: ObjectRef, handle: &ObjectHandle) -> Result<()> {
            self.calls.borrow_mut().push(object_ref);
            if self.parse_active.get() {
                return Err(Error::Internal(
                    "INTERNAL ERROR: QPDF: re-entrant parsing detected\nThis is a qpdf bug. Please report at https://github.com/qpdf/qpdf/issues"
                        .into(),
                ));
            }
            let value = if object_ref == ObjectRef::new(2, 0) {
                ObjectValue::Name(b"Sig".to_vec())
            } else if object_ref == ObjectRef::new(3, 0) {
                ObjectValue::String(b"indirect".to_vec())
            } else {
                return Err(Error::Internal(
                    "unexpected signature probe reference".into(),
                ));
            };
            handle.set_resolved(value);
            Ok(())
        }
    }

    struct SignatureProbeResolver {
        resolver: Weak<dyn DocumentResolver>,
        parse_active: Rc<Cell<bool>>,
    }

    impl HandleResolver for SignatureProbeResolver {
        fn indirect_handle(&mut self, object_ref: ObjectRef) -> ObjectHandle {
            ObjectHandle::new_indirect_with_resolver(object_ref, self.resolver.clone())
        }

        fn begin_parse(&self) -> Result<()> {
            if self.parse_active.replace(true) {
                return Err(Error::Internal(
                    "INTERNAL ERROR: QPDF: re-entrant parsing detected\nThis is a qpdf bug. Please report at https://github.com/qpdf/qpdf/issues"
                        .into(),
                ));
            }
            Ok(())
        }

        fn end_parse(&self) {
            self.parse_active.set(false);
        }
    }

    fn signature_probe_resolver() -> (SignatureProbeResolver, Rc<SignatureProbeDocument>) {
        let parse_active = Rc::new(Cell::new(false));
        let document = Rc::new(SignatureProbeDocument {
            calls: RefCell::new(Vec::new()),
            parse_active: parse_active.clone(),
        });
        let erased: Rc<dyn DocumentResolver> = document.clone();
        (
            SignatureProbeResolver {
                resolver: Rc::downgrade(&erased),
                parse_active,
            },
            document,
        )
    }

    #[test]
    fn signature_probe_resolver_rejects_a_nested_parse_guard_entry() {
        let (resolver, _document) = signature_probe_resolver();
        resolver.begin_parse().unwrap();
        assert!(matches!(
            resolver.begin_parse(),
            Err(Error::Internal(message)) if message.starts_with("INTERNAL ERROR: QPDF: re-entrant parsing detected")
        ));
        resolver.end_parse();
    }

    #[test]
    fn signature_probe_document_covers_indirect_string_and_unknown_reference() {
        let (mut resolver, _document) = signature_probe_resolver();
        let indirect_name = resolver.indirect_handle(ObjectRef::new(2, 0));
        assert!(indirect_name.try_is_name_and_equals(b"Sig").unwrap());

        let indirect_string = resolver.indirect_handle(ObjectRef::new(3, 0));
        assert!(indirect_string.try_is_string().unwrap());

        let unknown = resolver.indirect_handle(ObjectRef::new(99, 0));
        assert_eq!(
            unknown.try_is_string().unwrap_err().to_string(),
            "unexpected signature probe reference"
        );
    }

    struct WarningSink {
        warnings: RefCell<Vec<String>>,
    }

    impl DocumentResolver for WarningSink {
        fn resolve_indirect(&self, _object_ref: ObjectRef, _handle: &ObjectHandle) -> Result<()> {
            Ok(())
        }

        fn warn(&self, warning: Exc) -> Result<()> {
            self.warnings
                .borrow_mut()
                .push(String::from_utf8_lossy(warning.what_bytes()).into_owned());
            Ok(())
        }
    }

    fn contextual_resolver() -> (ContextualResolver, Rc<WarningSink>) {
        let sink = Rc::new(WarningSink {
            warnings: RefCell::new(Vec::new()),
        });
        let erased: Rc<dyn DocumentResolver> = sink.clone();
        (
            ContextualResolver {
                resolver: Rc::downgrade(&erased),
            },
            sink,
        )
    }

    #[test]
    fn detached_resolver_has_no_pdf_identity() {
        let resolver = WarningSink {
            warnings: RefCell::new(Vec::new()),
        };

        assert_eq!(resolver.pdf_unique_id(), None);
    }

    #[test]
    fn detached_and_offset_handle_resolvers_preserve_reference_identity() {
        let mut detached_resolver = super::DetachedHandles {
            description_template: Some(Rc::new(b"parsed object,  at offset $PO".to_vec())),
            warning_object_description: None,
        };
        let detached = detached_resolver.indirect_handle(ObjectRef::new(7, 2));
        assert_eq!(detached.object_ref(), Some(ObjectRef::new(7, 2)));

        let mut base = NullResolver;
        assert_eq!(
            HandleResolver::contextless_warning_object_description(&base),
            None
        );
        let mut rebasing = OffsetHandleResolver {
            resolver: &mut base,
            base_offset: 100,
            top_level_offset: Some(500),
        };
        let no_offset = rebasing.indirect_handle(ObjectRef::new(9, 3));
        assert_eq!(no_offset.object_ref(), Some(ObjectRef::new(9, 3)));
        let handle = rebasing.indirect_handle_at(ObjectRef::new(8, 0), 0);
        assert_eq!(handle.object_ref(), Some(ObjectRef::new(8, 0)));
    }

    struct RecordingDecrypter {
        calls: Vec<Vec<u8>>,
        fail: bool,
    }

    impl StringDecrypter for RecordingDecrypter {
        fn decrypt_string(&mut self, bytes: &mut Vec<u8>) -> Result<()> {
            self.calls.push(bytes.clone());
            if self.fail {
                return Err(Error::Internal("decrypter failure".into()));
            }
            bytes.extend_from_slice(b"-plain");
            Ok(())
        }
    }

    fn parse_with_null_resolver(bytes: &'static [u8]) -> LiveParsedObject {
        let mut input = CountingInput::new(bytes);
        let mut resolver = NullResolver;
        parse_live_file_object(&mut input, &mut resolver, false).expect("live file object")
    }

    // This catches a production regression where the parser decrypts words,
    // skips nested literal strings, or invokes the callback after it has lost
    // the token's original bytes. Removing token-time callback invocation from
    // the String branch makes this test fail.
    #[test]
    fn live_file_parser_decrypter_decrypts_each_literal_string_but_not_words() {
        let mut input =
            CountingInput::new(b"<< /Top (top) /Items [(array)] /Nested << /Value (dict) >> >>");
        let mut resolver = NullResolver;
        let mut decrypter = RecordingDecrypter {
            calls: Vec::new(),
            fail: false,
        };

        let parsed = parse_live_file_object_with_decrypter(
            &mut input,
            &mut resolver,
            Some(&mut decrypter),
            false,
        )
        .expect("decrypted dictionary");

        let values = parsed.value.peek_as_dictionary().expect("dictionary");
        assert_eq!(
            values
                .get(b"/Top".as_slice())
                .and_then(ObjectHandle::peek_as_string),
            Some(b"top-plain".to_vec())
        );
        assert_eq!(
            values
                .get(b"/Items".as_slice())
                .and_then(ObjectHandle::peek_as_array)
                .and_then(|items| items.first().cloned())
                .and_then(|item| item.peek_as_string()),
            Some(b"array-plain".to_vec())
        );
        assert_eq!(
            values
                .get(b"/Nested".as_slice())
                .and_then(ObjectHandle::peek_as_dictionary)
                .and_then(|nested| nested.get(b"/Value".as_slice()).cloned())
                .and_then(|value| value.peek_as_string()),
            Some(b"dict-plain".to_vec())
        );
        assert_eq!(
            decrypter.calls,
            vec![b"top".to_vec(), b"array".to_vec(), b"dict".to_vec()]
        );

        let mut word_input = CountingInput::new(b"unknown-word");
        let word = parse_live_file_object_with_decrypter(
            &mut word_input,
            &mut resolver,
            Some(&mut decrypter),
            false,
        )
        .expect("unknown words recover as strings");
        assert_eq!(word.value.peek_as_string(), Some(b"unknown-word".to_vec()));
        assert_eq!(
            decrypter.calls.len(),
            3,
            "words must not enter StringDecrypter"
        );
    }

    // This catches a production regression where the live parser swallows a
    // string-decryption failure and continues with ciphertext. Replacing `?`
    // at the callback boundary with recovery would make this fail.
    #[test]
    fn live_file_parser_decrypter_propagates_failures() {
        let mut input = CountingInput::new(b"(ciphertext)");
        let mut resolver = NullResolver;
        let mut decrypter = RecordingDecrypter {
            calls: Vec::new(),
            fail: true,
        };

        let error = parse_live_file_object_with_decrypter(
            &mut input,
            &mut resolver,
            Some(&mut decrypter),
            false,
        )
        .expect_err("decrypter errors must reach the file-object caller");

        assert!(matches!(error, Error::Internal(message) if message == "decrypter failure"));
        assert_eq!(decrypter.calls, vec![b"ciphertext".to_vec()]);
    }

    // qpdf's `QPDF::ParseGuard` constructor (`include/qpdf/QPDF.hh:803-809`)
    // throwing means its destructor never runs, so a rejected guard entry
    // must leave the object body untouched and never call the matching exit.
    #[test]
    fn parse_short_circuits_before_the_body_when_the_guard_rejects_entry() {
        let mut input = CountingInput::new(b"42");
        let mut resolver = GuardSpyResolver {
            events: RefCell::new(Vec::new()),
            reject_entry: true,
        };

        let error = parse_live_file_object(&mut input, &mut resolver, false)
            .expect_err("a rejected guard entry must fail the parse");

        assert!(
            matches!(&error, Error::Internal(message) if message == "test: re-entrant parse rejected")
        );
        assert_eq!(*resolver.events.borrow(), vec!["begin"]);
        assert_eq!(
            input.reads.iter().sum::<usize>(),
            0,
            "the body must never read from the input once entry is rejected"
        );
    }

    // The ObjStm member route reaches the parser through
    // `OffsetHandleResolver`, which rebases offsets and forwards every other
    // resolver method. qpdf holds the guard on that route too:
    // `QPDF::readObjectInStream` constructs the parser with `this` as its
    // context (`libqpdf/QPDF.cc:1459`), exactly as `readObject` does. An
    // adapter that forwarded the handle methods but not the guard would let
    // this one route parse unguarded.
    #[test]
    fn the_rebasing_adapter_forwards_the_parse_guard() {
        let resolver = GuardSpyResolver {
            events: RefCell::new(Vec::new()),
            reject_entry: false,
        };
        let mut resolver = resolver;

        super::parse_qpdf_direct_object_handle_with_diagnostics(b"42", 0, None, &mut resolver)
            .expect("the object parses");

        assert_eq!(*resolver.events.borrow(), vec!["begin", "end"]);
    }

    // qpdf's `QPDF::ParseGuard` is a stack-local RAII object
    // (`include/qpdf/QPDF.hh:797-816`): its destructor runs on every exit
    // from `QPDFParser::parse`, a thrown exception included.
    #[test]
    fn parse_restores_the_guard_even_when_the_body_fails() {
        // The leading `1 0 R` also exercises `GuardSpyResolver::indirect_handle`
        // before the trailing string reaches the failing decrypter.
        let mut input = CountingInput::new(b"[1 0 R (ciphertext)]");
        let mut resolver = GuardSpyResolver {
            events: RefCell::new(Vec::new()),
            reject_entry: false,
        };
        let mut decrypter = RecordingDecrypter {
            calls: Vec::new(),
            fail: true,
        };

        let error = parse_live_file_object_with_decrypter(
            &mut input,
            &mut resolver,
            Some(&mut decrypter),
            false,
        )
        .expect_err("a failing decrypter must fail the parse");

        assert!(matches!(&error, Error::Internal(message) if message == "decrypter failure"));
        assert_eq!(*resolver.events.borrow(), vec!["begin", "end"]);
    }

    #[test]
    fn live_file_parser_signature_probe_reports_qpdf_reentrant_parse_for_indirect_type() {
        let mut input =
            CountingInput::new(b"<< /Type 2 0 R /ByteRange [0 10 20 30] /Contents (cipher) >>");
        let (mut resolver, document) = signature_probe_resolver();
        let mut decrypter = RecordingDecrypter {
            calls: Vec::new(),
            fail: false,
        };

        let error = parse_live_file_object_with_decrypter(
            &mut input,
            &mut resolver,
            Some(&mut decrypter),
            false,
        )
        .expect_err("qpdf rejects resolving an indirect type during parse");
        assert!(matches!(
            error,
            Error::Internal(message) if message.starts_with("INTERNAL ERROR: QPDF: re-entrant parsing detected")
        ));
        assert_eq!(document.calls.borrow().as_slice(), [ObjectRef::new(2, 0)]);
    }

    #[test]
    fn live_file_parser_signature_probe_short_circuits_indirect_contents_without_raw_capture() {
        let mut input = CountingInput::new(b"<< /Type /Sig /ByteRange [] /Contents 3 0 R >>");
        let (mut resolver, document) = signature_probe_resolver();

        let parsed =
            parse_live_file_object(&mut input, &mut resolver, false).expect("signature dictionary");
        let values = parsed.value.peek_as_dictionary().expect("dictionary");
        let contents = values
            .get(b"/Contents".as_slice())
            .expect("indirect contents");

        assert!(!contents.is_resolved());
        assert!(document.calls.borrow().is_empty());
    }

    #[test]
    fn live_file_parser_signature_probe_short_circuits_indirect_type_without_raw_capture() {
        let mut input = CountingInput::new(b"<< /Type 2 0 R /Contents (plain) >>");
        let (mut resolver, document) = signature_probe_resolver();

        let parsed =
            parse_live_file_object(&mut input, &mut resolver, false).expect("page dictionary");
        let values = parsed.value.peek_as_dictionary().expect("dictionary");
        let type_value = values.get(b"/Type".as_slice()).expect("indirect type");

        assert!(!type_value.is_resolved());
        assert!(document.calls.borrow().is_empty());
    }

    #[test]
    fn live_file_parser_signature_probe_short_circuits_non_signature_contents_type() {
        let mut input = CountingInput::new(b"<< /Type /Page /Contents 3 0 R >>");
        let (mut resolver, document) = signature_probe_resolver();

        let parsed =
            parse_live_file_object(&mut input, &mut resolver, false).expect("page dictionary");
        let values = parsed.value.peek_as_dictionary().expect("dictionary");
        let contents = values
            .get(b"/Contents".as_slice())
            .expect("indirect contents");

        assert!(!contents.is_resolved());
        assert!(document.calls.borrow().is_empty());
    }

    // This catches a production regression where a completed signature
    // dictionary retains the decrypted Contents value. Removing the
    // completed-dictionary predicate makes this test fail while ordinary
    // signature-like dictionaries continue to expose plaintext strings.
    #[test]
    fn live_file_parser_decrypter_restores_signature_contents_only_with_byte_range() {
        let mut signature_input = CountingInput::new(
            b"<< /Type /Sig /ByteRange [0 10 20 30] /Contents (cipher) /Reason (reason) >>",
        );
        let (mut resolver, warnings) = contextual_resolver();
        let indirect = resolver.indirect_handle(ObjectRef::new(9, 0));
        warnings
            .resolve_indirect(ObjectRef::new(9, 0), &indirect)
            .expect("test warning sink resolver");
        let mut decrypter = RecordingDecrypter {
            calls: Vec::new(),
            fail: false,
        };

        let signature = parse_live_file_object_with_decrypter(
            &mut signature_input,
            &mut resolver,
            Some(&mut decrypter),
            false,
        )
        .expect("signature dictionary");
        let signature_values = signature.value.peek_as_dictionary().expect("dictionary");
        let contents = signature_values
            .get(b"/Contents".as_slice())
            .expect("signature contents");
        assert_eq!(contents.peek_as_string(), Some(b"cipher".to_vec()));
        assert_eq!(contents.get_parsed_offset(), 48);
        contents
            .object_warning("signature contents warning")
            .expect("restored signature contents keeps the parser context");
        assert_eq!(
            warnings.warnings.borrow().as_slice(),
            ["signature contents warning"]
        );
        assert_eq!(
            signature_values
                .get(b"/Reason".as_slice())
                .and_then(ObjectHandle::peek_as_string),
            Some(b"reason-plain".to_vec())
        );
        assert_eq!(
            decrypter.calls,
            vec![b"cipher".to_vec(), b"reason".to_vec()]
        );

        let mut non_signature_input = CountingInput::new(b"<< /Type /Sig /Contents (cipher) >>");
        let non_signature = parse_live_file_object_with_decrypter(
            &mut non_signature_input,
            &mut resolver,
            Some(&mut decrypter),
            false,
        )
        .expect("dictionary without byte range");
        assert_eq!(
            non_signature
                .value
                .peek_as_dictionary()
                .and_then(|values| values.get(b"/Contents".as_slice()).cloned())
                .and_then(|contents| contents.peek_as_string()),
            Some(b"cipher-plain".to_vec())
        );
    }

    // This catches a production regression where the live adapter retains a
    // completed token or replays the object prefix after a delimiter. The
    // expected positions are derived from `QPDFTokenizer::nextToken`: the
    // delimiter is read once to terminate `12`, then unread and re-read as
    // ignorable input for `/A`; completed-token bytes are read only once.
    #[test]
    fn live_token_source_unreads_only_the_delimiter_between_completed_tokens() {
        let mut input = CountingInput::new(b"12 /A");
        let mut tokens = LiveTokenSource::new(&mut input);

        let first = tokens.next_token().expect("first token");
        assert_eq!(first.token_type, TokenType::Integer);
        assert_eq!(first.value, b"12");
        assert_eq!(first.start, 0);
        assert_eq!(tokens.tell().unwrap(), 2);

        let second = tokens.next_token().expect("second token");
        assert_eq!(second.token_type, TokenType::Name);
        assert_eq!(second.value, b"/A");
        assert_eq!(second.start, 3);
        assert_eq!(tokens.tell().unwrap(), 5);

        drop(tokens);
        assert_eq!(input.reads, vec![1, 1, 2, 1, 1]);
    }

    #[test]
    fn live_token_source_keeps_integer_tokens_in_qpdf_sized_representation() {
        let mut input = CountingInput::new(b"12 34 R");
        let mut tokens = LiveTokenSource::new(&mut input);

        let first = tokens.next_live_token().expect("first integer");
        assert_eq!(first.end(), 2);
        assert!(matches!(
            first,
            super::LiveToken::Integer {
                value: 12,
                start: 0,
                end: 2,
            }
        ));
        assert!(matches!(
            tokens.next_live_token().expect("second integer"),
            super::LiveToken::Integer {
                value: 34,
                start: 3,
                end: 5,
            }
        ));
        assert!(matches!(
            tokens.next_live_token().expect("reference marker"),
            super::LiveToken::Owned(token)
                if token.token_type == TokenType::Word && token.value == b"R"
        ));
    }

    #[test]
    fn live_token_source_compacts_qpdf_scalar_tokens_without_owned_buffers() {
        let mut input = CountingInput::new(b"[true false null] <<>> {}");
        let mut tokens = LiveTokenSource::new(&mut input);

        assert!(matches!(
            tokens.next_live_token().expect("array open"),
            super::LiveToken::Simple {
                token_type: TokenType::ArrayOpen,
                start: 0,
                end: 1,
            }
        ));
        assert!(matches!(
            tokens.next_live_token().expect("boolean"),
            super::LiveToken::Bool {
                value: true,
                start: 1,
                end: 5,
            }
        ));
        assert!(matches!(
            tokens.next_live_token().expect("false boolean"),
            super::LiveToken::Bool {
                value: false,
                start: 6,
                end: 11,
            }
        ));
        assert!(matches!(
            tokens.next_live_token().expect("null"),
            super::LiveToken::Simple {
                token_type: TokenType::Null,
                start: 12,
                end: 16,
            }
        ));
        assert!(matches!(
            tokens.next_live_token().expect("array close"),
            super::LiveToken::Simple {
                token_type: TokenType::ArrayClose,
                start: 16,
                end: 17,
            }
        ));
        assert!(matches!(
            tokens.next_live_token().expect("dictionary open"),
            super::LiveToken::Simple {
                token_type: TokenType::DictOpen,
                start: 18,
                end: 20,
            }
        ));
        assert!(matches!(
            tokens.next_live_token().expect("dictionary close"),
            super::LiveToken::Simple {
                token_type: TokenType::DictClose,
                start: 20,
                end: 22,
            }
        ));
        assert!(matches!(
            tokens.next_live_token().expect("brace open"),
            super::LiveToken::Simple {
                token_type: TokenType::BraceOpen,
                start: 23,
                end: 24,
            }
        ));
        assert!(matches!(
            tokens.next_live_token().expect("brace close"),
            super::LiveToken::Simple {
                token_type: TokenType::BraceClose,
                start: 24,
                end: 25,
            }
        ));
        assert!(matches!(
            tokens.next_live_token().expect("EOF"),
            super::LiveToken::Simple {
                token_type: TokenType::Eof,
                start: 25,
                end: 25,
            }
        ));
    }

    #[test]
    fn live_token_source_drops_parser_unused_raw_token_bytes() {
        let mut input = CountingInput::new(b"/A 1.25 Do");
        let mut tokens = LiveTokenSource::new(&mut input);

        assert!(matches!(
            tokens.next_live_token().expect("name"),
            super::LiveToken::Owned(token)
                if token.token_type == TokenType::Name
                    && token.value == b"/A"
                    && token.raw.is_empty()
        ));
        assert!(matches!(
            tokens.next_live_token().expect("real"),
            super::LiveToken::Owned(token)
                if token.token_type == TokenType::Real
                    && token.value == b"1.25"
                    && token.raw.is_empty()
        ));
        assert!(matches!(
            tokens.next_live_token().expect("word"),
            super::LiveToken::Owned(token)
                if token.token_type == TokenType::Word
                    && token.value == b"Do"
                    && token.raw.is_empty()
        ));
    }

    // An integer whose digits overflow `i64` must still leave the input where
    // the next read expects it. qpdf unreads the delimiter and calls
    // `setLastOffset` inside `QPDFTokenizer::nextToken`
    // (`QPDFTokenizer.cc:961-968`), and only raises the `QUtil::string_to_ll`
    // range error afterwards from `QPDFParser::parse` (`QPDFParser.cc:87-88`).
    // `QPDF::resolve` catches it and resolves the object to null
    // (`QPDF.cc:1737-1748`), so the bookkeeping has to already be settled.
    #[test]
    fn live_token_source_settles_input_bookkeeping_before_integer_overflow() {
        let mut input = CountingInput::new(b"99999999999999999999 /A");
        let mut tokens = LiveTokenSource::new(&mut input);

        let error = tokens
            .next_live_token()
            .expect_err("overflowing integer conversion");
        assert!(
            matches!(&error, Error::System(message) if message
                == "overflow/underflow converting 99999999999999999999 to 64-bit integer"),
            "{error:?}"
        );
        assert_eq!(tokens.tell().unwrap(), 20);
        assert_eq!(tokens.last_offset(), 0);

        // The delimiter was unread rather than consumed, so the following name
        // is still readable from the same source.
        assert!(matches!(
            tokens.next_live_token().expect("token after the failure"),
            super::LiveToken::Owned(token)
                if token.token_type == TokenType::Name && token.value == b"/A"
        ));
    }

    #[test]
    fn live_token_source_keeps_repeated_integer_candidates_allocation_free() {
        let mut input = CountingInput::new(b"1 2 3 4 5");
        let mut tokens = LiveTokenSource::new(&mut input);

        for expected in [1, 2, 3, 4, 5] {
            assert!(matches!(
                tokens.next_live_token().expect("integer"),
                super::LiveToken::Integer { value, .. } if value == expected
            ));
        }
    }

    #[test]
    fn live_file_parser_flushes_a_run_of_integer_candidates() {
        let mut input = CountingInput::new(b"[1 2 3]");
        let mut resolver = NullResolver;
        let parsed = parse_live_file_object(&mut input, &mut resolver, false)
            .expect("consecutive integers should parse as array values");
        let values = parsed.value.peek_as_array().expect("array value");
        assert_eq!(
            values
                .iter()
                .map(ObjectHandle::peek_as_integer)
                .collect::<Vec<_>>(),
            [Some(1), Some(2), Some(3)]
        );
    }

    #[test]
    fn owned_live_token_source_reports_a_ready_token_state_error() {
        let mut input = CountingInput::new(b"1");
        let mut tokens = LiveTokenSource::new(&mut input);
        tokens
            .tokenizer
            .present_eof()
            .expect("EOF should make the push tokenizer ready");

        assert!(matches!(
            tokens.next_token(),
            Err(Error::Internal(message)) if message == "live tokenizer state error: TokenWaiting"
        ));
    }

    // This catches the production regression where file-object parsing falls
    // back to a growing slice and restarts at its first byte. The real parser
    // must return after `]`, retain qpdf's opening-delimiter offset, and have
    // replayed only delimiters that become the next token (the integer's
    // whitespace and the name's closing-array delimiter).
    #[test]
    fn live_file_object_parser_consumes_one_object_without_replaying_its_prefix() {
        let mut input = CountingInput::new(b" \n[12 /A] tail");
        let mut resolver = NullResolver;

        let parsed =
            parse_live_file_object(&mut input, &mut resolver, false).expect("array object");

        assert!(parsed.empty.is_none());
        assert_eq!(parsed.parsed_offset, 2);
        assert!(matches!(
            parsed.value.into_direct_value(),
            Some((ObjectValue::Array(values), 2))
                if matches!(values.as_slice(), [first, second]
                    if first.peek_as_integer() == Some(12) && second.peek_as_name() == Some(b"A".to_vec()))
        ));
        assert_eq!(input.position, 9);
        assert_eq!(input.reads, vec![1, 1, 1, 1, 1, 2, 1, 1, 2, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn live_file_parser_uses_qpdfs_top_level_and_nested_offsets() {
        let mut scalar_input = CountingInput::new(b"  /Top");
        let mut resolver = NullResolver;
        let scalar = parse_live_file_object(&mut scalar_input, &mut resolver, false).expect("name");
        assert_eq!(scalar.parsed_offset, 0, "leading whitespace is included");

        let mut nested_input = CountingInput::new(b" \n[/Nested]");
        let nested =
            parse_live_file_object(&mut nested_input, &mut resolver, false).expect("array");
        assert_eq!(
            nested.parsed_offset, 2,
            "the array owns its opening delimiter"
        );
        assert_eq!(
            nested
                .value
                .peek_as_array()
                .expect("array value")
                .first()
                .expect("name item")
                .get_parsed_offset(),
            3,
            "nested scalar offsets start at their own token"
        );
    }

    #[test]
    fn live_file_parser_stops_after_qpdfs_sixth_bad_token() {
        let mut input = CountingInput::new(b"[ } } } } } } 1 ]");
        let mut resolver = NullResolver;

        let parsed =
            parse_live_file_object(&mut input, &mut resolver, false).expect("recovered null");

        assert!(!parsed.value.is_initialized());
        assert_eq!(
            parsed
                .diagnostics
                .iter()
                .map(|diagnostic| diagnostic.message.as_slice())
                .collect::<Vec<_>>(),
            vec![
                b"treating unexpected brace token as null".as_slice(),
                b"treating unexpected brace token as null".as_slice(),
                b"treating unexpected brace token as null".as_slice(),
                b"treating unexpected brace token as null".as_slice(),
                b"treating unexpected brace token as null".as_slice(),
                b"treating unexpected brace token as null".as_slice(),
                b"too many errors; giving up on reading object".as_slice(),
            ]
        );
        assert_eq!(input.position, 13, "tokens after the give-up remain unread");
    }

    #[test]
    fn live_file_parser_recovers_the_501st_nested_container_as_null() {
        let input = vec![b'['; MAX_PARSE_DEPTH + 1];
        let leaked: &'static [u8] = Box::leak(input.into_boxed_slice());
        let mut input = CountingInput::new(leaked);
        let mut resolver = NullResolver;

        let parsed =
            parse_live_file_object(&mut input, &mut resolver, false).expect("recovered null");

        assert!(!parsed.value.is_initialized());
        assert_eq!(
            parsed
                .diagnostics
                .last()
                .map(|diagnostic| diagnostic.message.as_slice()),
            Some(b"limits error(parser-max-nesting): ignoring excessively deeply nested data structure".as_slice())
        );
    }

    #[test]
    fn live_file_parser_accepts_qpdfs_500_container_limit_on_a_small_stack() {
        let mut bytes = vec![b'['; MAX_PARSE_DEPTH];
        bytes.extend(std::iter::repeat_n(b']', MAX_PARSE_DEPTH));
        let leaked: &'static [u8] = Box::leak(bytes.into_boxed_slice());
        let outcome = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(move || {
                let mut input = CountingInput::new(leaked);
                let mut resolver = NullResolver;
                // qpdf's parser owns a heap `std::vector<StackFrame>`
                // (`QPDFParser.hh:75`), while `QPDF_Array` keeps its normal
                // shared-ownership destructor (`QPDF_Array.hh:19`). Keep this
                // small-stack test scoped to the former: qpdf itself exits
                // 139 after parsing and then destroying this tree with a
                // 256 KiB process stack.
                let parsed = std::mem::ManuallyDrop::new(
                    parse_live_file_object(&mut input, &mut resolver, false)
                        .expect("500 nested containers must parse"),
                );
                parsed.value.peek_is_null()
            })
            .expect("spawn small-stack parser thread")
            .join()
            .expect("live parser must not overflow the caller stack");

        assert!(!outcome, "a valid 500-level array must not recover to null");
    }

    #[test]
    fn live_file_parser_drops_qpdfs_500_container_limit_on_a_normal_stack() {
        let mut bytes = vec![b'['; MAX_PARSE_DEPTH];
        bytes.extend(std::iter::repeat_n(b']', MAX_PARSE_DEPTH));
        let leaked: &'static [u8] = Box::leak(bytes.into_boxed_slice());
        let mut input = CountingInput::new(leaked);
        let mut resolver = NullResolver;

        let parsed = parse_live_file_object(&mut input, &mut resolver, false)
            .expect("500 nested containers must parse");

        assert!(
            !parsed.value.peek_is_null(),
            "a valid 500-level array must not recover to null"
        );
        // Normal scope exit destroys the parsed object tree, as qpdf does
        // outside the intentionally constrained parser-stack probe above.
    }

    #[test]
    fn objstm_member_uses_the_live_file_recovery_and_decoded_stream_offsets() {
        // This is deliberately malformed: qpdf keeps the scalar under a fake
        // key and warns at qpdf's dictionary-frame offset (just after `<<`),
        // rather than taking the legacy strict-parser error branch.
        let mut input = CountingInput::new(b"<< 12 >> next-member");
        let mut resolver = NullResolver;
        let parsed = parse_live_file_object(&mut input, &mut resolver, false)
            .expect("recovered ObjStm member");
        let object = parsed.value;
        let diagnostics = parsed.diagnostics;

        assert_eq!(
            object
                .try_get_key(b"/QPDFFake1")
                .expect("fake key")
                .peek_as_integer(),
            Some(12)
        );
        assert_eq!(
            diagnostics
                .iter()
                .map(|diagnostic| (diagnostic.relative_offset, diagnostic.message.as_slice()))
                .collect::<Vec<_>>(),
            vec![(
                2,
                b"expected dictionary key but found non-name object; inserting key /QPDFFake1"
                    .as_slice()
            )]
        );
    }

    #[test]
    fn live_parser_returns_handle_children() {
        let mut input = CountingInput::new(b"<< /Child 4 >>");
        let mut resolver = NullResolver;
        let parsed = parse_live_file_object(&mut input, &mut resolver, false)
            .expect("live object parser returns a handle");

        let child = parsed
            .value
            .try_get_key(b"/Child")
            .expect("dictionary child");
        assert_eq!(child.peek_as_integer(), Some(4));
    }

    #[test]
    fn live_file_parser_exercises_document_context_recovery_tokens() {
        let word = parse_with_null_resolver(b"bare-word");
        assert_eq!(word.value.peek_as_string(), Some(b"bare-word".to_vec()));
        assert_eq!(
            word.diagnostics[0].message.as_slice(),
            b"unknown token while reading object; treating as string"
        );

        let array_close = parse_with_null_resolver(b"]");
        assert!(!array_close.value.is_initialized());
        assert_eq!(
            array_close.diagnostics[0].message.as_slice(),
            b"treating unexpected array close token as null"
        );

        let dictionary_close = parse_with_null_resolver(b">>");
        assert!(!dictionary_close.value.is_initialized());
        assert_eq!(
            dictionary_close.diagnostics[0].message.as_slice(),
            b"unexpected dictionary close token"
        );

        let eof = parse_with_null_resolver(b"");
        assert!(!eof.value.is_initialized());
        assert_eq!(eof.diagnostics[0].message.as_slice(), b"unexpected EOF");

        let array_eof = parse_with_null_resolver(b"[");
        assert!(!array_eof.value.is_initialized());
        assert_eq!(
            array_eof
                .diagnostics
                .iter()
                .map(|diagnostic| diagnostic.message.as_slice())
                .collect::<Vec<_>>(),
            vec![
                b"parse error while reading object".as_slice(),
                b"unexpected EOF".as_slice()
            ]
        );

        let dictionary_eof = parse_with_null_resolver(b"<<");
        assert!(!dictionary_eof.value.is_initialized());
        assert_eq!(
            dictionary_eof
                .diagnostics
                .iter()
                .map(|diagnostic| diagnostic.message.as_slice())
                .collect::<Vec<_>>(),
            vec![
                b"parse error while reading object".as_slice(),
                b"unexpected EOF".as_slice()
            ]
        );
    }

    #[test]
    fn live_file_parser_exercises_dictionary_recovery_and_reference_edges() {
        let missing_value = parse_with_null_resolver(b"<< /Last >>");
        let missing_value_entries = missing_value
            .value
            .peek_as_dictionary()
            .expect("dictionary");
        assert!(missing_value_entries
            .get(b"/Last".as_slice())
            .is_some_and(ObjectHandle::peek_is_null));
        assert_eq!(
            missing_value.diagnostics[0].message.as_slice(),
            b"dictionary ended prematurely; using null as value for last key"
        );

        let duplicate = parse_with_null_resolver(b"<< /K 1 /K 2 >>");
        let duplicate_entries = duplicate.value.peek_as_dictionary().expect("dictionary");
        assert_eq!(
            duplicate_entries
                .get(b"/K".as_slice())
                .and_then(ObjectHandle::peek_as_integer),
            Some(2)
        );
        assert_eq!(
            duplicate.diagnostics[0].message.as_slice(),
            b"dictionary has duplicated key /K; last occurrence overrides earlier ones"
        );

        let collision = parse_with_null_resolver(b"<< /QPDFFake1 1 2 >>");
        let collision_entries = collision.value.peek_as_dictionary().expect("dictionary");
        assert_eq!(
            collision_entries
                .get(b"/QPDFFake2".as_slice())
                .and_then(ObjectHandle::peek_as_integer),
            Some(2)
        );
        assert_eq!(
            collision.diagnostics[0].message.as_slice(),
            b"expected dictionary key but found non-name object; inserting key /QPDFFake2"
        );

        let invalid_reference = parse_with_null_resolver(b"[ 0 0 R ]");
        assert!(invalid_reference
            .value
            .peek_as_array()
            .is_some_and(|items| items.len() == 1 && items[0].peek_is_null()));

        let mut input = CountingInput::new(b"[ 2147483648 0 R ]");
        let mut resolver = NullResolver;
        let parsed = parse_live_file_object(&mut input, &mut resolver, false)
            .expect("qpdf reports an out-of-range object number as a warning");
        assert!(!parsed.value.is_initialized());
        assert_eq!(
            parsed.diagnostics.last().map(|d| d.message.as_slice()),
            Some(b"treating object as null because of error during parsing: integer out of range converting 2147483648 from a 8-byte signed type to a 4-byte signed type".as_slice())
        );

        let mut input = CountingInput::new(b"<< /Columns 9900000000000000000 /Predictor 12 >>");
        let mut resolver = NullResolver;
        let parsed = parse_live_file_object(&mut input, &mut resolver, false)
            .expect("qpdf reports an oversized integer as a warning");
        assert!(!parsed.value.is_initialized());
        assert_eq!(
            parsed.diagnostics.last().map(|d| d.message.as_slice()),
            Some(b"treating object as null because of error during parsing: overflow/underflow converting 9900000000000000000 to 64-bit integer".as_slice())
        );

        let nested_reference = parse_with_null_resolver(b"[ 1 0 R ]");
        let nested_reference_items = nested_reference.value.peek_as_array().expect("array");
        assert_eq!(
            nested_reference_items
                .first()
                .and_then(ObjectHandle::object_ref),
            Some(ObjectRef::new(1, 0))
        );
    }

    #[test]
    fn integer_token_conversion_matches_qpdf_runtime_overflow_boundary() {
        let minimum = Token::new(TokenType::Integer, b"-9223372036854775808".to_vec());
        assert_eq!(parse_integer_token(&minimum).unwrap(), i64::MIN);

        let mut invalid_utf8 = Token::new(TokenType::Integer, vec![0xff]);
        invalid_utf8.start = 17;
        assert!(matches!(
            parse_integer_token(&invalid_utf8),
            Err(Error::Parse { offset: 17, message }) if message == "invalid integer"
        ));

        let overflow = Token::new(TokenType::Integer, b"99999999999999999999".to_vec());
        assert!(matches!(
            parse_integer_token(&overflow),
            Err(Error::System(message))
                if message == "overflow/underflow converting 99999999999999999999 to 64-bit integer"
        ));

        let invalid = Token::new(TokenType::Integer, b"not-an-integer".to_vec());
        assert!(matches!(
            parse_integer_token(&invalid),
            Err(Error::Parse { message, .. }) if message == "invalid integer"
        ));
    }

    #[test]
    fn live_dictionary_recovery_reserves_orphan_name_fake_keys() {
        let mut input = CountingInput::new(b"");
        let mut resolver = NullResolver;
        let mut tokens = LiveTokenSource::new(&mut input);
        let mut parser = LiveFileParser {
            tokens: &mut tokens,
            resolver: &mut resolver,
            integer_count: 0,
            integer_buffer: [None, None],
            diagnostics: Vec::new(),
            good_count: 0,
            bad_count: 0,
            max_bad_count: crate::global::Limits::parser_max_errors(),
            empty: None,
            has_context: true,
            decrypter: None,
            content_stream: false,
            sanity_checks: false,
        };
        let frame = LiveFrame::Dictionary {
            values: std::collections::BTreeMap::from([(
                b"/QPDFFake1".to_vec(),
                ObjectHandle::integer(1),
            )]),
            orphan_values: vec![
                ObjectHandle::name(b"QPDFFake1".to_vec()),
                ObjectHandle::integer(2),
            ],
            pending_key: None,
            contents: None,
            start: 0,
            frame_offset: 2,
        };

        let parsed = parser
            .finish_dictionary(frame)
            .expect("dictionary recovery");
        let values = parsed.peek_as_dictionary().expect("dictionary");
        assert_eq!(
            values
                .get(b"/QPDFFake2".as_slice())
                .and_then(ObjectHandle::peek_as_name),
            Some(b"QPDFFake1".to_vec())
        );
        assert_eq!(
            values
                .get(b"/QPDFFake3".as_slice())
                .and_then(ObjectHandle::peek_as_integer),
            Some(2)
        );
        assert_eq!(parser.diagnostics.len(), 2);
    }

    #[test]
    fn live_file_parser_reports_a_replayed_tokenizer_error_once() {
        let parsed = parse_with_null_resolver(b"[1 0 /A#zB]");

        assert!(parsed.value.peek_as_array().is_some());
        assert_eq!(
            parsed
                .diagnostics
                .iter()
                .map(|diagnostic| diagnostic.message.as_slice())
                .collect::<Vec<_>>(),
            vec![b"name with stray # will not work with PDF >= 1.2".as_slice()]
        );
    }

    #[test]
    fn live_file_parser_resets_the_bad_token_streak_after_good_tokens() {
        let parsed = parse_with_null_resolver(b"[ /A /B /C /D /E } ]");

        assert!(parsed.value.peek_as_array().is_some());
        assert_eq!(
            parsed
                .diagnostics
                .iter()
                .map(|diagnostic| diagnostic.message.as_slice())
                .collect::<Vec<_>>(),
            vec![b"treating unexpected brace token as null".as_slice()]
        );
    }

    fn parse_with_flags(
        bytes: &'static [u8],
        has_context: bool,
        sanity_checks: bool,
    ) -> Result<LiveParsedObject> {
        let mut input = CountingInput::new(bytes);
        let mut resolver = NullResolver;
        super::parse_live_object_with_context(
            &mut input,
            &mut resolver,
            has_context,
            None,
            false,
            sanity_checks,
        )
    }

    fn exc_detail(result: Result<LiveParsedObject>) -> Option<Vec<u8>> {
        let error = result.err();
        let exc = error.as_ref().and_then(|error| match error {
            Error::Exc(exc) => Some(exc),
            _ => None, // cov:ignore: test failure arm for a non-QPDFExc error
        });
        exc.map(|exc| exc.get_message_detail().to_vec())
    }

    // qpdf 12.4.3 `Parser::warn` throws when the parser has no context, so
    // every recovery warning becomes the caller's `QPDFExc`.
    #[test]
    fn contextless_recovery_warnings_become_errors() {
        let cases: [(&'static [u8], bool, &[u8]); 7] = [
            (
                b"99999999999999999999",
                false,
                b"treating object as null because of error during parsing: overflow/underflow converting 99999999999999999999 to 64-bit integer",
            ),
            (b"<< /A ] >>", false, b"treating unexpected array close token as null"),
            (
                b"<< /A ] >>",
                true,
                b"unexpected array close token; giving up on reading object",
            ),
            (
                b"[ >> ]",
                true,
                b"unexpected dictionary close token; giving up on reading object",
            ),
            (
                b"[ endobj ]",
                true,
                b"unexpected 'endobj' or 'endstream' while reading object; giving up on reading object",
            ),
            (
                b"<< /A 1 2 >>",
                true,
                b"expected dictionary keys but found non-name objects; ignoring",
            ),
            (
                b"[ bare ]",
                true,
                b"unknown token while reading object; treating as null",
            ),
        ];
        for (bytes, sanity_checks, detail) in cases {
            assert_eq!(
                exc_detail(parse_with_flags(bytes, false, sanity_checks)),
                Some(detail.to_vec())
            );
        }
    }

    #[test]
    fn sanity_checks_give_up_on_corrupt_containers() {
        let cases: [(&'static [u8], &[u8]); 4] = [
            (b"<< /A ] >>", b"unexpected array close token; giving up on reading object"),
            (b"[ >> ]", b"unexpected dictionary close token; giving up on reading object"),
            (
                b"[ endstream ]",
                b"unexpected 'endobj' or 'endstream' while reading object; giving up on reading object",
            ),
            (b"[ bare 1 ]", b"unknown token while reading object; treating as null"),
        ];
        for (bytes, last) in cases {
            let parsed = parse_with_flags(bytes, true, true).expect("warnings, not errors");
            assert_eq!(
                parsed.diagnostics.last().map(|d| d.message.as_slice()),
                Some(last)
            );
        }
        let dropped = parse_with_flags(b"<< /A 1 2 >>", true, true).expect("dictionary");
        assert_eq!(
            dropped
                .value
                .peek_as_dictionary()
                .map(|entries| entries.len()),
            Some(1),
            "the orphan value is dropped, not given a fake key"
        );
    }

    fn leaked_array(items: usize, prefix: &str) -> &'static [u8] {
        let mut bytes = format!("[ {prefix}");
        // Names, not integers: qpdf's buffered integers bypass the check.
        for _ in 0..items {
            bytes.push_str("/a ");
        }
        bytes.push(']');
        Box::leak(bytes.into_bytes().into_boxed_slice())
    }

    #[test]
    fn damaged_containers_stop_at_qpdfs_5000_element_limit() {
        let errors_before = crate::global::Limits::errors();
        let recovery = parse_with_flags(leaked_array(5_001, ""), true, true).expect("warning");
        assert!(!recovery.value.is_initialized());
        assert_eq!(
            recovery.diagnostics.last().map(|d| d.message.as_slice()),
            Some(b"limits error(parser-max-container-size): encountered an array or dictionary with more than 5000 elements during xref recovery; giving up on reading object".as_slice())
        );

        // One bad token switches an ordinary parse to the damaged limit.
        let damaged = parse_with_flags(leaked_array(5_001, "} "), true, false).expect("warning");
        assert!(!damaged.value.is_initialized());
        assert_eq!(
            damaged.diagnostics.last().map(|d| d.message.as_slice()),
            Some(b"limits error(parser-max-container-size-damaged): encountered errors while parsing an array or dictionary with more than 5000 elements; giving up on reading object".as_slice())
        );
        assert_eq!(crate::global::Limits::errors(), errors_before + 2);

        let ordinary = parse_with_flags(leaked_array(5_001, ""), true, false).expect("array");
        assert_eq!(
            ordinary.value.peek_as_array().map(|items| items.len()),
            Some(5_001)
        );
    }

    #[test]
    fn live_file_parser_recovers_the_501st_dictionary_as_null() {
        let mut bytes = Vec::new();
        for _ in 0..=MAX_PARSE_DEPTH {
            bytes.extend_from_slice(b"<<");
        }
        let leaked: &'static [u8] = Box::leak(bytes.into_boxed_slice());

        let parsed = parse_with_null_resolver(leaked);
        assert!(!parsed.value.is_initialized());
        assert_eq!(
            parsed
                .diagnostics
                .last()
                .map(|diagnostic| diagnostic.message.as_slice()),
            Some(b"limits error(parser-max-nesting): ignoring excessively deeply nested data structure".as_slice())
        );
    }

    #[test]
    fn slice_live_input_and_objstm_empty_body_keep_live_parser_coordinates() {
        let mut input = SliceLiveInput::new(b"x");
        input.seek(1).expect("seek within input");
        assert_eq!(input.read_byte().expect("read"), None);
        input
            .finish()
            .expect("slice input has no adapter-owned read-ahead to flush");
        assert!(matches!(
            input.seek(2),
            Err(crate::Error::Parse { offset: 2, .. })
        ));
        input.seek(0).expect("rewind");
        assert!(matches!(
            input.unread_byte(),
            Err(crate::Error::Internal(_))
        ));

        let mut live_input = CountingInput::new(b"endobj");
        let mut resolver = NullResolver;
        let empty =
            parse_live_file_object(&mut live_input, &mut resolver, false).expect("empty body");
        assert_eq!(empty.empty, Some(0));
        assert_eq!(live_input.position, 0, "endobj remains unread");

        let mut empty_input = CountingInput::new(b"endobj");
        let mut empty_resolver = NullResolver;
        let parsed = parse_live_file_object(&mut empty_input, &mut empty_resolver, false)
            .expect("ObjStm empty");
        assert!(!parsed.value.is_initialized());
        assert_eq!(parsed.empty, Some(0));
        assert_eq!(
            parsed
                .diagnostics
                .iter()
                .map(|diagnostic| (diagnostic.relative_offset, diagnostic.message.as_slice()))
                .collect::<Vec<_>>(),
            vec![(0, b"empty object treated as null".as_slice())]
        );
    }

    #[test]
    fn handle_parser_preserves_empty_objects_and_wrapper_delegations() {
        let mut resolver = NullResolver;
        let (value, parsed_offset, diagnostics) =
            super::parse_qpdf_direct_object_handle_with_diagnostics(
                b" \nendobj\n",
                0,
                None,
                &mut resolver,
            )
            .expect("empty handle object");
        assert!(matches!(value, ObjectValue::Null));
        assert_eq!(parsed_offset, super::NO_PARSED_OFFSET);
        assert_eq!(
            diagnostics,
            vec![super::ParserDiagnostic {
                relative_offset: 2,
                message: b"empty object treated as null".to_vec(),
            }]
        );

        let mut rebasing = super::OffsetHandleResolver {
            resolver: &mut resolver,
            base_offset: 17,
            top_level_offset: None,
        };
        let direct = HandleResolver::direct_handle(&mut rebasing, ObjectValue::Integer(42));
        assert_eq!(direct.peek_as_integer(), Some(42));
        assert_eq!(HandleResolver::description_template(&rebasing), None);
    }
}
