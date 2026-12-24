//! PDF lexical tokenization.
//!
//! Mirrors qpdf 11.9.0 libqpdf/QPDFTokenizer.cc.
//!

use std::ops::Range;

use crate::{pdf_syntax::write_name_escaped, Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenType {
    Bad,
    ArrayClose,
    ArrayOpen,
    BraceClose,
    BraceOpen,
    DictClose,
    DictOpen,
    Integer,
    Name,
    Real,
    String,
    Null,
    Bool,
    Word,
    Eof,
    Space,
    Comment,
    InlineImage,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub token_type: TokenType,
    pub value: Vec<u8>,
    pub raw: Vec<u8>,
    pub error_message: Option<Vec<u8>>,
    pub(crate) error_offset: usize,
    pub start: usize,
    pub(crate) end: usize,
}

impl PartialEq for Token {
    fn eq(&self, other: &Self) -> bool {
        self.token_type != TokenType::Bad
            && self.token_type == other.token_type
            && self.value == other.value
    }
}

impl Token {
    /// Construct a token from its type and value, as qpdf's
    /// `QPDFTokenizer::Token(type, value)` does: a string or name token gets
    /// its canonical unparsed form as its raw text, any other type uses the
    /// value itself.
    #[doc(alias = "Token")]
    pub fn new(token_type: TokenType, value: Vec<u8>) -> Self {
        let raw = match token_type {
            TokenType::Name => canonical_name_raw(&value),
            TokenType::String => canonical_string_raw(&value),
            _ => value.clone(),
        };
        Self::from_parts(token_type, value, raw, None, 0..0)
    }

    pub(crate) fn from_parts(
        token_type: TokenType,
        value: Vec<u8>,
        raw: Vec<u8>,
        error_message: Option<Vec<u8>>,
        range: Range<usize>,
    ) -> Self {
        Self {
            token_type,
            value,
            raw,
            error_message,
            error_offset: range.start,
            start: range.start,
            end: range.end,
        }
    }

    /// Return whether this is an integer token.
    #[doc(alias = "isInteger")]
    pub fn is_integer(&self) -> bool {
        self.token_type == TokenType::Integer
    }

    /// Return whether this is a word (operator) token.
    #[doc(alias = "isWord")]
    pub fn is_word(&self) -> bool {
        self.token_type == TokenType::Word
    }

    /// Return whether this is a word token with the given value.
    #[doc(alias = "isWord")]
    pub fn is_word_value(&self, value: &[u8]) -> bool {
        self.is_word() && self.value == value
    }
}

fn canonical_name_raw(value: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(value.len());
    raw.push(b'/');
    crate::writer::output::with_buffer_sink(&mut raw, |out| {
        write_name_escaped(out, value.strip_prefix(b"/").unwrap_or(value))
    })
    .expect("writing a PDF name to a Vec cannot fail");
    raw
}

fn canonical_string_raw(value: &[u8]) -> Vec<u8> {
    let mut non_ascii = 0usize;
    let mut force_hex = false;
    for &byte in value {
        if byte > 126 {
            non_ascii += 1;
        } else if byte >= 32 {
            continue;
        } else if byte >= 24 {
            non_ascii += 1;
        } else if !matches!(byte, b'\n' | b'\r' | b'\t' | b'\x08' | b'\x0c') {
            force_hex = true;
            break;
        }
    }
    let use_hex = force_hex || 5 * non_ascii > value.len();
    if use_hex {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut raw = Vec::with_capacity(value.len() * 2 + 2);
        raw.push(b'<');
        for &byte in value {
            raw.push(HEX[(byte >> 4) as usize]);
            raw.push(HEX[(byte & 0x0f) as usize]);
        }
        raw.push(b'>');
        return raw;
    }

    let mut raw = Vec::with_capacity(value.len() + 2);
    raw.push(b'(');
    for &byte in value {
        match byte {
            b'\n' => raw.extend_from_slice(br"\n"),
            b'\r' => raw.extend_from_slice(br"\r"),
            b'\t' => raw.extend_from_slice(br"\t"),
            b'\x08' => raw.extend_from_slice(br"\b"),
            b'\x0c' => raw.extend_from_slice(br"\f"),
            b'(' => raw.extend_from_slice(br"\("),
            b')' => raw.extend_from_slice(br"\)"),
            b'\\' => raw.extend_from_slice(br"\\"),
            32..=126 | 160..=255 => raw.push(byte),
            _ => {
                raw.push(b'\\');
                raw.push(b'0' + ((byte >> 6) & 0x07));
                raw.push(b'0' + ((byte >> 3) & 0x07));
                raw.push(b'0' + (byte & 0x07));
            }
        }
    }
    raw.push(b')');
    raw
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenizerStateError {
    TokenWaiting,
    ImproperInlineImageState,
}

pub(crate) struct PushedToken {
    pub(crate) token: Token,
    pub(crate) unread: Option<u8>,
}

/// qpdf's live parser consumes integer candidates from the tokenizer's
/// current buffers and retains only their numeric value. Keep this push-mode
/// result allocation-free; the general [`PushedToken`] path remains owned for
/// consumers that need token bytes after the tokenizer is reset.
pub(crate) struct PushedInteger {
    /// Outcome of converting the raw digits, carried rather than raised so the
    /// caller can settle the input bookkeeping first. `QPDFTokenizer::nextToken`
    /// unreads the delimiter and calls `setLastOffset` before any conversion
    /// runs (`QPDFTokenizer.cc:961-968`); the `QUtil::string_to_ll` range error
    /// is thrown later, from `QPDFParser::parse` (`QPDFParser.cc:87-88`).
    pub(crate) value: Result<i64>,
    pub(crate) raw_len: usize,
    pub(crate) unread: Option<u8>,
}

/// qpdf's live parser does not need owned bytes for short structural and
/// boolean/null tokens. Keep their token type (and boolean value) while the
/// tokenizer reuses its internal buffers for the next token.
pub(crate) enum PushedSimpleToken {
    Bool {
        value: bool,
        raw_len: usize,
        unread: Option<u8>,
    },
    Simple {
        token_type: TokenType,
        raw_len: usize,
        unread: Option<u8>,
    },
}

pub(crate) enum PushedLiveToken {
    Integer(PushedInteger),
    Simple(PushedSimpleToken),
    Owned(PushedLiveOwnedToken),
}

pub(crate) struct PushedLiveOwnedToken {
    pub(crate) token_type: TokenType,
    pub(crate) value: Vec<u8>,
    pub(crate) error_message: Option<Vec<u8>>,
    pub(crate) raw_len: usize,
    pub(crate) unread: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    InHexString,
    InString,
    InHexStringSecond,
    Name,
    Literal,
    InSpace,
    InComment,
    StringEscape,
    CharCode,
    StringAfterCr,
    Lt,
    Gt,
    InlineImage,
    Sign,
    Number,
    Real,
    Decimal,
    NameHex1,
    NameHex2,
    BeforeToken,
    TokenReady,
}

pub struct Tokenizer<'a> {
    input: &'a [u8],
    pos: usize,
    state: State,
    allow_eof: bool,
    include_ignorable: bool,
    token_type: TokenType,
    value: Vec<u8>,
    raw: Vec<u8>,
    error_message: Option<Vec<u8>>,
    before_token: bool,
    in_token: bool,
    char_to_unread: Option<u8>,
    inline_image_bytes: usize,
    bad: bool,
    string_depth: usize,
    char_code: u16,
    hex_byte: u8,
    digit_count: usize,
    token_start: usize,
}

impl Tokenizer<'static> {
    pub(crate) fn push() -> Self {
        Self::new(b"")
    }
}

impl<'a> Tokenizer<'a> {
    pub fn new(input: &'a [u8]) -> Self {
        Self {
            input,
            pos: 0,
            state: State::BeforeToken,
            allow_eof: false,
            include_ignorable: false,
            token_type: TokenType::Bad,
            value: Vec::new(),
            raw: Vec::new(),
            error_message: None,
            before_token: true,
            in_token: false,
            char_to_unread: None,
            inline_image_bytes: 0,
            bad: false,
            string_depth: 0,
            char_code: 0,
            hex_byte: 0,
            digit_count: 0,
            token_start: 0,
        }
    }
}

impl<'a> Tokenizer<'a> {
    pub fn allow_eof(&mut self) {
        self.allow_eof = true;
    }

    pub fn include_ignorable(&mut self) {
        self.include_ignorable = true;
    }

    #[inline]
    pub(crate) fn present_character(
        &mut self,
        byte: u8,
    ) -> std::result::Result<(), TokenizerStateError> {
        if self.state == State::TokenReady {
            return Err(TokenizerStateError::TokenWaiting);
        }
        self.handle_character(byte);
        if self.in_token {
            self.raw.push(byte);
        }
        Ok(())
    }

    pub(crate) fn present_eof(&mut self) -> std::result::Result<(), TokenizerStateError> {
        match self.state {
            State::Name
            | State::NameHex1
            | State::NameHex2
            | State::Number
            | State::Real
            | State::Sign
            | State::Decimal
            | State::Literal => {
                self.present_character(b'\x0c')?;
                self.in_token = true;
            }
            State::BeforeToken => {
                self.token_type = TokenType::Eof;
            }
            State::InSpace => {
                self.token_type = if self.include_ignorable {
                    TokenType::Space
                } else {
                    TokenType::Eof // cov:ignore: InSpace is entered only when ignorable tokens are included
                };
            }
            State::InComment => {
                self.token_type = if self.include_ignorable {
                    TokenType::Comment
                } else {
                    TokenType::Bad
                };
            }
            State::TokenReady => {}
            State::InHexString
            | State::InString
            | State::InHexStringSecond
            | State::StringEscape
            | State::CharCode
            | State::StringAfterCr
            | State::Lt
            | State::Gt
            | State::InlineImage => {
                self.token_type = TokenType::Bad;
                self.error_message = Some("EOF while reading token".into());
            }
        }
        self.state = State::TokenReady;
        Ok(())
    }

    #[inline]
    pub(crate) fn get_token(&mut self) -> Option<PushedToken> {
        if self.state != State::TokenReady {
            return None;
        }
        self.take_pushed_token()
    }

    fn take_pushed_token(&mut self) -> Option<PushedToken> {
        let unread = if !self.in_token && !self.before_token {
            self.char_to_unread
        } else {
            None
        };
        let token = self.take_ready_token();
        self.reset();
        Some(PushedToken { token, unread })
    }

    /// Consume a live integer or a short token without moving its
    /// tokenizer-owned byte buffers into an owned [`Token`]. qpdf's
    /// `QPDFParser::parseRemainder` keeps the two integer candidates as
    /// numeric values and offsets while `QPDFTokenizer::nextToken` reuses
    /// `raw_val` on the next token (`QPDFParser.cc:140-175`,
    /// `QPDFTokenizer.cc:921-925`).
    #[inline]
    pub(crate) fn get_live_token(&mut self) -> Option<PushedLiveToken> {
        if self.state != State::TokenReady {
            return None;
        }
        self.take_live_token()
    }

    fn take_live_token(&mut self) -> Option<PushedLiveToken> {
        let raw_len = self.raw.len();
        let unread = if !self.in_token && !self.before_token {
            self.char_to_unread
        } else {
            None
        };
        let token_type = self.token_type;
        let compact = match token_type {
            TokenType::Integer => PushedLiveToken::Integer(PushedInteger {
                value: parse_integer_bytes(&self.raw, self.token_start),
                raw_len,
                unread,
            }),
            TokenType::Bool => PushedLiveToken::Simple(PushedSimpleToken::Bool {
                value: self.raw == b"true",
                raw_len,
                unread,
            }),
            TokenType::ArrayClose
            | TokenType::ArrayOpen
            | TokenType::BraceClose
            | TokenType::BraceOpen
            | TokenType::DictClose
            | TokenType::DictOpen
            | TokenType::Eof
            | TokenType::Null => PushedLiveToken::Simple(PushedSimpleToken::Simple {
                token_type,
                raw_len,
                unread,
            }),
            TokenType::Bad
            | TokenType::Name
            | TokenType::Real
            | TokenType::String
            | TokenType::Word => {
                // Copy out rather than `mem::take`, so the buffers keep their
                // capacity for the next token (`reset` clears them), as qpdf's
                // tokenizer reuses `val`/`raw_val`; the copy is one exact-size
                // allocation instead of regrowing an empty buffer byte by byte.
                let value = match token_type {
                    TokenType::Name | TokenType::String => self.value.as_slice().to_vec(),
                    TokenType::Real | TokenType::Word => self.raw.as_slice().to_vec(),
                    TokenType::Bad => Vec::new(),
                    _ => unreachable!("checked"), // cov:ignore: outer token match proves this variant
                };
                PushedLiveToken::Owned(PushedLiveOwnedToken {
                    token_type,
                    value,
                    error_message: self.error_message.take(),
                    raw_len,
                    unread,
                })
            }
            TokenType::Space | TokenType::Comment | TokenType::InlineImage => return None, // cov:ignore: excluded by live tokenizer mode
        };
        self.reset();
        Some(compact)
    }

    fn reset(&mut self) {
        self.state = State::BeforeToken;
        self.token_type = TokenType::Bad;
        self.value.clear();
        self.raw.clear();
        self.error_message = None;
        self.before_token = true;
        self.in_token = false;
        self.char_to_unread = None;
        self.inline_image_bytes = 0;
        self.string_depth = 0;
        self.bad = false;
        self.char_code = 0;
        self.hex_byte = 0;
        self.digit_count = 0;
        self.token_start = self.pos;
    }

    fn take_ready_token(&mut self) -> Token {
        // Copy rather than move the buffers out, so that their capacity is
        // reused by the next token (`reset` clears them) instead of growing
        // again from empty, as qpdf's `QPDFTokenizer` reuses `val`/`raw_val`.
        let value = if matches!(self.token_type, TokenType::Name | TokenType::String) {
            self.value.clone()
        } else {
            self.raw.clone()
        };
        let end = self.token_start + self.raw.len();
        Token::from_parts(
            self.token_type,
            value,
            self.raw.clone(),
            self.error_message.take(),
            self.token_start..end,
        )
    }

    fn handle_character(&mut self, byte: u8) {
        match self.state {
            State::InSpace => self.in_space(byte),
            State::InComment => self.in_comment(byte),
            State::Lt => self.in_lt(byte),
            State::Gt => self.in_gt(byte),
            State::InString => self.in_string(byte),
            State::Name => self.in_name(byte),
            State::Number => self.in_number(byte),
            State::Real => self.in_real(byte),
            State::StringAfterCr => self.in_string_after_cr(byte),
            State::StringEscape => self.in_string_escape(byte),
            State::CharCode => self.in_char_code(byte),
            State::Literal => self.in_literal(byte),
            State::InlineImage => self.in_inline_image(byte),
            State::InHexString => self.in_hex_string(byte),
            State::InHexStringSecond => self.in_hex_string_second(byte),
            State::NameHex1 => self.in_name_hex1(byte),
            State::NameHex2 => self.in_name_hex2(byte),
            State::Sign => self.in_sign(byte),
            State::Decimal => self.in_decimal(byte),
            State::BeforeToken => self.in_before_token(byte),
            State::TokenReady => unreachable!("checked by present_character"), // cov:ignore: caller rejects a waiting token
        }
    }

    fn in_before_token(&mut self, byte: u8) {
        if is_ws(byte) {
            self.before_token = !self.include_ignorable;
            self.in_token = self.include_ignorable;
            if self.include_ignorable {
                self.state = State::InSpace;
            }
        } else if byte == b'%' {
            self.before_token = !self.include_ignorable;
            self.in_token = self.include_ignorable;
            self.state = State::InComment;
        } else {
            self.before_token = false;
            self.in_token = true;
            self.in_top(byte);
        }
    }

    fn in_top(&mut self, byte: u8) {
        match byte {
            b'(' => {
                self.string_depth = 1;
                self.state = State::InString;
            }
            b'<' => self.state = State::Lt,
            b'>' => self.state = State::Gt,
            b')' => {
                self.token_type = TokenType::Bad;
                self.error_message = Some("unexpected )".into());
                self.state = State::TokenReady;
            }
            b'[' => {
                self.token_type = TokenType::ArrayOpen;
                self.state = State::TokenReady;
            }
            b']' => {
                self.token_type = TokenType::ArrayClose;
                self.state = State::TokenReady;
            }
            b'{' => {
                self.token_type = TokenType::BraceOpen;
                self.state = State::TokenReady;
            }
            b'}' => {
                self.token_type = TokenType::BraceClose;
                self.state = State::TokenReady;
            }
            b'/' => {
                self.state = State::Name;
                self.value.push(byte);
            }
            b'0'..=b'9' => self.state = State::Number,
            b'+' | b'-' => self.state = State::Sign,
            b'.' => self.state = State::Decimal,
            _ => self.state = State::Literal,
        }
    }

    fn in_space(&mut self, byte: u8) {
        if !is_ws(byte) {
            self.token_type = TokenType::Space;
            self.in_token = false;
            self.char_to_unread = Some(byte);
            self.state = State::TokenReady;
        }
    }

    fn in_comment(&mut self, byte: u8) {
        if matches!(byte, b'\r' | b'\n') {
            if self.include_ignorable {
                self.token_type = TokenType::Comment;
                self.in_token = false;
                self.char_to_unread = Some(byte);
                self.state = State::TokenReady;
            } else {
                self.state = State::BeforeToken;
            }
        }
    }

    fn in_string(&mut self, byte: u8) {
        match byte {
            b'\\' => self.state = State::StringEscape,
            b'(' => {
                self.value.push(byte);
                self.string_depth += 1;
            }
            b')' => {
                self.string_depth -= 1;
                if self.string_depth == 0 {
                    self.token_type = TokenType::String;
                    self.state = State::TokenReady;
                } else {
                    self.value.push(byte);
                }
            }
            b'\r' => {
                self.value.push(b'\n');
                self.state = State::StringAfterCr;
            }
            b'\n' => self.value.push(byte),
            _ => self.value.push(byte),
        }
    }

    fn in_name(&mut self, byte: u8) {
        if is_token_delimiter(byte) {
            self.token_type = if self.bad {
                TokenType::Bad
            } else {
                TokenType::Name
            };
            self.in_token = false;
            self.char_to_unread = Some(byte);
            self.state = State::TokenReady;
        } else if byte == b'#' {
            self.char_code = 0;
            self.state = State::NameHex1;
        } else {
            self.value.push(byte);
        }
    }

    fn in_name_hex1(&mut self, byte: u8) {
        self.hex_byte = byte;
        if let Some(value) = hex_value(byte) {
            self.char_code = u16::from(value) << 4;
            self.state = State::NameHex2;
        } else {
            self.error_message = Some("name with stray # will not work with PDF >= 1.2".into());
            self.value.push(0);
            self.state = State::Name;
            self.in_name(byte);
        }
    }

    fn in_name_hex2(&mut self, byte: u8) {
        if let Some(value) = hex_value(byte) {
            self.char_code |= u16::from(value);
        } else {
            self.error_message = Some("name with stray # will not work with PDF >= 1.2".into());
            self.value.push(0);
            self.value.push(self.hex_byte);
            self.state = State::Name;
            self.in_name(byte);
            return;
        }
        if self.char_code == 0 {
            self.error_message = Some("null character not allowed in name token".into());
            self.value.extend_from_slice(b"#00");
            self.state = State::Name;
            self.bad = true;
        } else {
            self.value.push(self.char_code as u8);
            self.state = State::Name;
        }
    }

    fn in_sign(&mut self, byte: u8) {
        if byte.is_ascii_digit() {
            self.state = State::Number;
        } else if byte == b'.' {
            self.state = State::Decimal;
        } else {
            self.state = State::Literal;
            self.in_literal(byte);
        }
    }

    fn in_decimal(&mut self, byte: u8) {
        if byte.is_ascii_digit() {
            self.state = State::Real;
        } else {
            self.state = State::Literal;
            self.in_literal(byte);
        }
    }

    fn in_number(&mut self, byte: u8) {
        if byte.is_ascii_digit() {
        } else if byte == b'.' {
            self.state = State::Real;
        } else if is_token_delimiter(byte) {
            self.token_type = TokenType::Integer;
            self.state = State::TokenReady;
            self.in_token = false;
            self.char_to_unread = Some(byte);
        } else {
            self.state = State::Literal;
        }
    }

    fn in_real(&mut self, byte: u8) {
        if byte.is_ascii_digit() {
        } else if is_token_delimiter(byte) {
            self.token_type = TokenType::Real;
            self.state = State::TokenReady;
            self.in_token = false;
            self.char_to_unread = Some(byte);
        } else {
            self.state = State::Literal;
        }
    }

    fn in_string_escape(&mut self, byte: u8) {
        self.state = State::InString;
        match byte {
            b'0'..=b'7' => {
                self.state = State::CharCode;
                self.char_code = 0;
                self.digit_count = 0;
                self.in_char_code(byte);
            }
            b'n' => self.value.push(b'\n'),
            b'r' => self.value.push(b'\r'),
            b't' => self.value.push(b'\t'),
            b'b' => self.value.push(b'\x08'),
            b'f' => self.value.push(b'\x0c'),
            b'\n' => {}
            b'\r' => self.state = State::StringAfterCr,
            _ => self.value.push(byte),
        }
    }

    fn in_string_after_cr(&mut self, byte: u8) {
        self.state = State::InString;
        if byte != b'\n' {
            self.in_string(byte);
        }
    }

    fn in_lt(&mut self, byte: u8) {
        if byte == b'<' {
            self.token_type = TokenType::DictOpen;
            self.state = State::TokenReady;
        } else {
            self.state = State::InHexString;
            self.in_hex_string(byte);
        }
    }

    fn in_gt(&mut self, byte: u8) {
        if byte == b'>' {
            self.token_type = TokenType::DictClose;
            self.state = State::TokenReady;
        } else {
            self.token_type = TokenType::Bad;
            self.error_message = Some("unexpected >".into());
            self.in_token = false;
            self.char_to_unread = Some(byte);
            self.state = State::TokenReady;
        }
    }

    fn in_literal(&mut self, byte: u8) {
        if is_token_delimiter(byte) {
            self.in_token = false;
            self.char_to_unread = Some(byte);
            self.state = State::TokenReady;
            self.token_type = match self.raw.as_slice() {
                b"true" | b"false" => TokenType::Bool,
                b"null" => TokenType::Null,
                _ => TokenType::Word,
            };
        }
    }

    fn in_hex_string(&mut self, byte: u8) {
        if let Some(value) = hex_value(byte) {
            self.char_code = u16::from(value) << 4;
            self.state = State::InHexStringSecond;
        } else if byte == b'>' {
            self.token_type = TokenType::String;
            self.state = State::TokenReady;
        } else if is_ws(byte) {
        } else {
            self.token_type = TokenType::Bad;
            self.error_message = Some(invalid_hex_character_message(byte));
            self.state = State::TokenReady;
        }
    }

    fn in_hex_string_second(&mut self, byte: u8) {
        if let Some(value) = hex_value(byte) {
            self.value.push((self.char_code | u16::from(value)) as u8);
            self.state = State::InHexString;
        } else if byte == b'>' {
            self.value.push(self.char_code as u8);
            self.token_type = TokenType::String;
            self.state = State::TokenReady;
        } else if is_ws(byte) {
        } else {
            self.token_type = TokenType::Bad;
            self.error_message = Some(invalid_hex_character_message(byte));
            self.state = State::TokenReady;
        }
    }

    fn in_char_code(&mut self, byte: u8) {
        let mut handled = false;
        if matches!(byte, b'0'..=b'7') {
            self.char_code = 8 * self.char_code + u16::from(byte - b'0');
            self.digit_count += 1;
            if self.digit_count < 3 {
                return;
            }
            handled = true;
        }
        self.value.push((self.char_code % 256) as u8);
        self.state = State::InString;
        if !handled {
            self.in_string(byte);
        }
    }

    fn in_inline_image(&mut self, _byte: u8) {
        if self.raw.len() + 1 == self.inline_image_bytes {
            self.token_type = TokenType::InlineImage;
            self.inline_image_bytes = 0;
            self.state = State::TokenReady;
        }
    }
}

fn parse_integer_bytes(bytes: &[u8], offset: usize) -> Result<i64> {
    let text = std::str::from_utf8(bytes).map_err(|_| Error::parse(offset, "invalid integer"))?;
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
        Err(_) => Err(Error::parse(offset, "invalid integer")),
    }
}

impl<'a> Tokenizer<'a> {
    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn expect_inline_image(&mut self) -> std::result::Result<(), TokenizerStateError> {
        if self.state == State::TokenReady {
            self.reset();
        } else if self.state != State::BeforeToken {
            return Err(TokenizerStateError::ImproperInlineImageState);
        }

        self.inline_image_bytes = self.find_ei().unwrap_or(0);
        self.before_token = false;
        self.in_token = true;
        self.state = State::InlineImage;
        Ok(())
    }

    fn find_ei(&mut self) -> Option<usize> {
        let initial_pos = self.pos;
        let mut search_pos = initial_pos;
        let mut candidate_distance = None;

        while search_pos < self.input.len() {
            let Some(relative_start) = self.input[search_pos..]
                .windows(2)
                .position(|window| window == b"EI")
            else {
                break;
            };
            let candidate_start = search_pos + relative_start;
            if let Some(after_ei) = word_token_at(self.input, candidate_start, b"EI") {
                candidate_distance = Some(candidate_start - initial_pos);
                let (plausible, next_search_pos) =
                    inline_lookahead_is_plausible(self.input, after_ei);
                if plausible {
                    break;
                }
                // qpdf continues from the cursor advanced by the rejected
                // lookahead, not from immediately after EI. This prevents an
                // EI embedded in the suspicious token from becoming the next
                // candidate (`libqpdf/QPDFTokenizer.cc:799-855`).
                search_pos = next_search_pos;
            } else {
                search_pos = candidate_start + 1;
            }
        }

        self.pos = initial_pos;
        candidate_distance
    }

    /// Read one token with qpdf's default `allow_bad = false` and `max_len = 0`
    /// options (`include/qpdf/QPDFTokenizer.hh:177-184`).
    pub fn read_token(&mut self) -> Result<Token> {
        self.read_token_with_options(false, 0)
    }

    /// Pull adapter matching qpdf 11.9.0 `QPDFTokenizer::readToken` and
    /// `nextToken` (`libqpdf/QPDFTokenizer.cc:887-965`) with explicit options.
    pub fn read_token_with_options(&mut self, allow_bad: bool, max_len: usize) -> Result<Token> {
        if self.state != State::InlineImage {
            self.reset();
        }
        self.token_start = self.pos;

        while self.state != State::TokenReady {
            match self.input.get(self.pos).copied() {
                Some(byte) => {
                    self.pos += 1;
                    self.handle_character(byte);
                    if self.before_token {
                        self.token_start += 1;
                    }
                    if self.in_token {
                        self.raw.push(byte);
                    }
                    if max_len != 0 && self.raw.len() >= max_len && self.state != State::TokenReady
                    {
                        self.token_type = TokenType::Bad;
                        self.state = State::TokenReady;
                        self.error_message =
                            Some("exceeded allowable length while reading token".into());
                    }
                }
                None => {
                    // cov:ignore-start: defensive propagation; pull EOF cannot fail in a non-ready state
                    self.present_eof().map_err(|error| {
                        Error::parse(
                            self.pos,
                            match error {
                                TokenizerStateError::TokenWaiting => {
                                    "tokenizer already has a token waiting"
                                }
                                TokenizerStateError::ImproperInlineImageState => {
                                    "tokenizer is in an improper inline image state"
                                }
                            },
                        )
                    })?;
                    // cov:ignore-end
                    // `allowEOF` is a pull-only policy in qpdf. Direct push
                    // callers always receive an EOF token
                    // (`libqpdf/QPDFTokenizer.cc:723-762,933-939`).
                    if self.token_type == TokenType::Eof && !self.allow_eof {
                        self.token_type = TokenType::Bad;
                        self.error_message = Some("unexpected EOF".into());
                    }
                }
            }
        }

        if !self.in_token && !self.before_token {
            self.pos = self.pos.saturating_sub(1);
        }
        let token = self.take_ready_token();
        self.reset();
        if token.token_type == TokenType::Bad && !allow_bad {
            return Err(Error::parse(
                token.start,
                token
                    .error_message
                    .as_deref()
                    .map(|message| String::from_utf8_lossy(message).into_owned())
                    .unwrap_or_else(|| "bad token".into()),
            ));
        }
        Ok(token)
    }

    pub fn set_position(&mut self, position: usize) -> Result<()> {
        if position > self.input.len() {
            return Err(Error::parse(
                position,
                "tokenizer position beyond end of input",
            ));
        }
        self.pos = position;
        self.reset();
        Ok(())
    }

    /// Consume exactly one byte at the current cursor.
    ///
    /// qpdf uses this after the `ID` operator to discard the byte that
    /// terminated the token (`libqpdf/QPDFObjectHandle.cc:1820-1825`).
    pub fn consume_one_byte(&mut self) -> Result<()> {
        if self.pos >= self.input.len() {
            return Err(Error::parse(self.pos, "missing separator after ID"));
        }
        self.pos += 1;
        self.reset();
        Ok(())
    }

    pub(crate) fn consume_one_byte_or(&mut self, default: u8) -> u8 {
        let byte = self.input.get(self.pos).copied().unwrap_or(default);
        if self.pos < self.input.len() {
            self.pos += 1;
        }
        self.reset();
        byte
    }

    /// `QPDF::readToken(input, max_len = 0)` (`libqpdf/QPDF.cc:1535-1539`):
    /// the document-level wrapper every non-content-stream `QPDF` reader
    /// calls instead of `QPDFTokenizer::readToken` (`read_token_with_options`, above)
    /// directly. It fixes `allow_bad = true` and threads `max_len` through
    /// unchanged, so a bad or malformed token comes back as an ordinary
    /// value for the caller to inspect rather than as an error.
    ///
    /// `m->tokenizer.allowEOF()` is called exactly once, in the `QPDF`
    /// constructor (`QPDF.cc:207-212`), and that single tokenizer is reused
    /// for the document's whole lifetime regardless of which `InputSource`
    /// a given call reads from. flpdf's `Tokenizer` folds qpdf's
    /// `QPDFTokenizer` and the `InputSource` it reads into one type for an
    /// already-materialized byte window, so each fresh `Tokenizer` built for
    /// one of these reads plays the role of one `readToken(input, max_len)`
    /// call against that persistent, EOF-enabled tokenizer: `allow_eof` is
    /// set again here rather than once at construction.
    ///
    /// This is the single entrypoint every *document-slice* realization of
    /// `QPDF::readToken` routes through. Two live-`InputSource` realizations
    /// sit outside it and cannot share a slice-based reader:
    /// `reader::resolver::read_stream_recovery_token` (qpdf's
    /// `findEndstream`, `QPDF.cc:1473`, owned by B11/C42) and
    /// `reader::resolver::linearization_candidate` (qpdf's `isLinearized`
    /// candidate scan, `QPDF_linearization.cc:120-122`). The slice readers
    /// that do route through here are: `ByteCursor::read_token`'s classic
    /// xref subsection lookahead and `startxref` value read, the trailer's
    /// `stream`-keyword lookahead, [`Self::next_object_stream_header_pair`]'s ObjStm
    /// header pair, the xref-reconstruction line scan's `int int obj`
    /// probe, and the canonical resolve path's `endstream`/`endobj` framing
    /// checks. `QPDFObjectHandle`'s own content-stream tokenization
    /// (`QPDFTokenizer::readToken` called directly, without a `QPDF`) is a
    /// different qpdf owner and does not route through this method.
    pub(crate) fn read_qpdf_token(&mut self, max_len: usize) -> Result<Token> {
        self.allow_eof();
        self.read_token_with_options(true, max_len)
    }

    /// Read and type-check one ObjStm header pair using qpdf's
    /// `QPDF::resolveObjectsInStream` order (`QPDF.cc:1799-1807`). qpdf reads
    /// both tokens before validating either and reports a type error at the
    /// second token's position, matching `InputSource::getLastOffset` after
    /// the second `readToken`.
    pub(crate) fn next_object_stream_header_pair(&mut self) -> Result<(i64, i64)> {
        let object_number = self.read_qpdf_token(0)?;
        let object_offset = self.read_qpdf_token(0)?;
        if !(object_number.is_integer() && object_offset.is_integer()) {
            return Err(Error::parse(
                object_offset.start,
                "expected integer in object stream header",
            ));
        }

        Ok((
            Self::parse_object_stream_integer(object_number)?,
            Self::parse_object_stream_integer(object_offset)?,
        ))
    }

    fn parse_object_stream_integer(token: Token) -> Result<i64> {
        std::str::from_utf8(&token.value)
            .ok()
            .and_then(|value| value.parse::<i64>().ok())
            .ok_or_else(|| Error::parse(token.start, "integer is out of range"))
    }
}

fn word_token_at(input: &[u8], start: usize, expected: &[u8]) -> Option<usize> {
    let end = start.checked_add(expected.len())?;
    if start == 0
        || input.get(start..end)? != expected
        || input
            .get(end)
            .is_some_and(|&byte| !is_token_delimiter(byte))
    {
        return None;
    }
    // Despite its preceding-delimiter comment, qpdf 11.9.0 checks only that
    // the absolute token start is nonzero and that the following byte is a
    // delimiter (`libqpdf/QPDFTokenizer.cc:45-72`).
    Some(end)
}

fn inline_lookahead_is_plausible(input: &[u8], after_ei: usize) -> (bool, usize) {
    let mut tokenizer = Tokenizer::new(&input[after_ei..]);
    tokenizer.allow_eof();

    for _ in 0..10 {
        let token = tokenizer
            .read_token_with_options(true, 0)
            .expect("allow_bad makes tokenizer errors observable as tokens");
        let next_search_pos = after_ei + tokenizer.position();
        if token.token_type == TokenType::Eof {
            return (true, next_search_pos);
        }
        if token.token_type == TokenType::Bad {
            return (false, next_search_pos);
        }
        if token.token_type == TokenType::Word {
            let mut found_alpha = false;
            let mut found_non_printable = false;
            let mut found_other = false;
            for &byte in &token.value {
                if byte.is_ascii_alphabetic() || byte == b'*' {
                    found_alpha = true;
                } else if (byte as i8) < 32 && !is_ws(byte) {
                    found_non_printable = true;
                    break;
                } else {
                    found_other = true;
                }
            }
            if found_non_printable || (found_alpha && found_other) {
                return (false, next_search_pos);
            }
        }
    }
    (true, after_ei + tokenizer.position())
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn invalid_hex_character_message(byte: u8) -> Vec<u8> {
    let mut message = b"invalid character (".to_vec();
    message.push(byte);
    message.extend_from_slice(b") in hexstring");
    message
}

pub(crate) fn is_ws(byte: u8) -> bool {
    matches!(
        byte,
        b'\0' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r' | b' '
    )
}

pub(crate) fn is_delimiter(byte: u8) -> bool {
    matches!(
        byte,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

fn is_token_delimiter(byte: u8) -> bool {
    is_ws(byte) || is_delimiter(byte)
}

#[cfg(test)]
mod tests {
    use super::{parse_integer_bytes, Tokenizer};
    use crate::Error;

    #[test]
    fn object_stream_header_pair_reads_both_tokens_before_type_checking() {
        let mut tokenizer = Tokenizer::new(b"2 0 << /Type");
        assert_eq!(
            tokenizer
                .next_object_stream_header_pair()
                .expect("first header pair is valid"),
            (2, 0)
        );
        let error = tokenizer
            .next_object_stream_header_pair()
            .expect_err("both tokens must be read before malformed-pair validation");
        assert!(
            matches!(
                &error,
                Error::Parse { offset, message }
                    if *offset == 7 && message == "expected integer in object stream header"
            ),
            "error={error:?}"
        );

        let mut tokenizer = Tokenizer::new(b"<< 0");
        let error = tokenizer
            .next_object_stream_header_pair()
            .expect_err("a malformed first token must not be accepted");
        assert!(
            matches!(
                &error,
                Error::Parse { offset, message }
                    if *offset == 3 && message == "expected integer in object stream header"
            ),
            "error={error:?}"
        );
    }

    #[test]
    fn compact_integer_parser_preserves_qpdf_overflow_failure() {
        let error = parse_integer_bytes(b"99999999999999999999", 17)
            .expect_err("overflow must remain a system conversion failure");
        assert!(matches!(
            error,
            Error::System(message)
                if message == "overflow/underflow converting 99999999999999999999 to 64-bit integer"
        ));
    }

    #[test]
    fn compact_integer_parser_preserves_qpdf_invalid_token_failure() {
        let error = parse_integer_bytes(b"not-an-integer", 23)
            .expect_err("non-UTF-8 or non-numeric bytes must remain a parse failure");
        assert!(matches!(
            error,
            Error::Parse { offset: 23, message } if message == "invalid integer"
        ));
    }
}
