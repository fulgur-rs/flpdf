//! Repair a hand-edited QDF file, as qpdf's `fix-qdf` tool does.
//!
//! qpdf correspondence: `qpdf/fix-qdf.cc` (`QdfFixer`).
//!
//! After a human edits a QDF-form PDF (the flat, normalized layout produced by
//! [`crate::PdfWriter::set_qdf_mode`] / `qpdf --qdf`), stream lengths, object
//! stream offset tables, cross-reference offsets, the trailer `/Size` and
//! `startxref` are stale. [`fix_qdf`] recomputes them from the current bytes
//! and copies every other line verbatim.
//!
//! Each piece qpdf inserts into its output stream is one `write` call on the
//! output, so a writer can reproduce how a C++ stream would buffer it.
//!
//! The input is processed one LF-terminated line at a time by a state
//! machine that follows qpdf 12.4.3's `fix-qdf` line for line: it recognizes
//! exact `N 0 obj` lines, object numbers must run `1..N` in file order
//! (object stream members included), the line after a stream's next object
//! header is replaced by the stream's measured length, and an exact
//! `%QDF: ignore_newline` line after a stream shortens that length by one
//! byte. An object whose dictionary has a `/Type /ObjStm` line is rewritten
//! from its `%% Object stream: object N` markers; one with no markers is
//! copied unchanged. A `/Type /XRef` object or a classic `xref` table is
//! regenerated, and everything after it is dropped.
//!
//! This module's line matching uses hand-written matchers equivalent to
//! qpdf's `std::regex` patterns, and the output goes to any
//! [`std::io::Write`] instead of a C++ `std::ostream` (bytes are unchanged).

use crate::{Error, Result};
use std::io::Write;

/// qpdf `QPDFXRefEntry`, restricted to the entry types `fix-qdf` creates.
#[derive(Debug, Clone, Copy)]
struct XRefEntry {
    entry_type: u8,
    field1: i64,
    field2: i64,
}

impl XRefEntry {
    fn get_offset(&self) -> Result<i64> {
        if self.entry_type != 1 {
            return Err(Error::Internal(
                "getOffset called for xref entry of type != 1".to_owned(),
            ));
        }
        Ok(self.field1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Top,
    InObj,
    InStream,
    AfterStream,
    InOstreamDict,
    InOstreamOffsets,
    InOstreamOuter,
    InOstreamObj,
    InXrefStreamDict,
    InLength,
    AtXref,
    BeforeTrailer,
    InTrailer,
    Done,
}

/// qpdf's `QdfFixer` (`qpdf/fix-qdf.cc`).
struct QdfFixer<'a, W: Write + ?Sized> {
    filename: &'a [u8],
    out: &'a mut W,
    state: State,
    lineno: usize,
    offset: i64,
    last_offset: i64,
    last_obj: i64,
    xref: Vec<XRefEntry>,
    stream_start: i64,
    stream_length: i64,
    xref_offset: i64,
    xref_f1_nbytes: usize,
    xref_f2_nbytes: usize,
    ostream: Vec<&'a [u8]>,
    ostream_offsets: Vec<i64>,
    ostream_discarded: Vec<&'a [u8]>,
    ostream_idx: i64,
    ostream_id: i64,
    ostream_extends: Vec<u8>,
    ostream_dict_lcount: usize,
}

/// Leading ASCII digits of `bytes` (`\d+`), if there is at least one.
fn digits(bytes: &[u8]) -> Option<&[u8]> {
    let n = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    (n > 0).then(|| &bytes[..n])
}

/// `^(\d+) 0 obj\n$`
fn match_n_0_obj(line: &[u8]) -> Option<&[u8]> {
    let number = digits(line)?;
    (&line[number.len()..] == b" 0 obj\n").then_some(number)
}

/// `/Extends (\d+ 0 R)`, leftmost match.
fn match_extends(line: &[u8]) -> Option<&[u8]> {
    const KEY: &[u8] = b"/Extends ";
    let mut from = 0;
    while let Some(pos) = find(&line[from..], KEY) {
        let start = from + pos + KEY.len();
        if let Some(number) = digits(&line[start..]) {
            let end = start + number.len();
            if line[end..].starts_with(b" 0 R") {
                return Some(&line[start..end + 4]);
            }
        }
        from += pos + 1;
    }
    None
}

/// `^%% Object stream: object (\d+)`
fn match_ostream_obj(line: &[u8]) -> Option<&[u8]> {
    digits(line.strip_prefix(b"%% Object stream: object ")?)
}

/// `^\d+\n$`
fn match_num(line: &[u8]) -> bool {
    digits(line).is_some_and(|number| &line[number.len()..] == b"\n")
}

/// `^  /Size \d+\n$`
fn match_size_n(line: &[u8]) -> bool {
    line.strip_prefix(b"  /Size ")
        .is_some_and(|rest| digits(rest).is_some_and(|number| &rest[number.len()..] == b"\n"))
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    find(haystack, needle).is_some()
}

/// `std::stoi` of a string of ASCII digits: out-of-range values throw
/// `std::out_of_range("stoi")`.
fn stoi(number: &[u8]) -> Result<i64> {
    std::str::from_utf8(number)
        .ok()
        .and_then(|text| text.parse::<i32>().ok())
        .map(i64::from)
        .ok_or_else(|| Error::System("stoi".to_owned()))
}

impl<'a, W: Write + ?Sized> QdfFixer<'a, W> {
    fn new(filename: &'a [u8], out: &'a mut W) -> Self {
        Self {
            filename,
            out,
            state: State::Top,
            lineno: 0,
            offset: 0,
            last_offset: 0,
            last_obj: 0,
            xref: Vec::new(),
            stream_start: 0,
            stream_length: 0,
            xref_offset: 0,
            xref_f1_nbytes: 0,
            xref_f2_nbytes: 0,
            ostream: Vec::new(),
            ostream_offsets: Vec::new(),
            ostream_discarded: Vec::new(),
            ostream_idx: 0,
            ostream_id: 0,
            ostream_extends: Vec::new(),
            ostream_dict_lcount: 0,
        }
    }

    fn write(&mut self, bytes: &[u8]) -> Result<()> {
        self.out.write_all(bytes)?;
        Ok(())
    }

    /// qpdf prints the message and exits with status 2.
    fn fatal(&self, message: &[u8]) -> Error {
        let mut text = self.filename.to_vec();
        text.extend_from_slice(format!(":{}: ", self.lineno).as_bytes());
        text.extend_from_slice(message);
        Error::SystemBytes(text)
    }

    fn process_lines(&mut self, input: &'a [u8]) -> Result<()> {
        self.lineno = 0;
        let mut more = true;
        let mut rest = input;
        while more {
            self.lineno += 1;
            self.last_offset = self.offset;
            let line = match rest.iter().position(|&b| b == b'\n') {
                None => {
                    more = false;
                    rest
                }
                Some(newline) => {
                    let (line, tail) = rest.split_at(newline + 1);
                    rest = tail;
                    line
                }
            };
            self.offset += line.len() as i64;
            self.process_line(line)?;
        }
        Ok(())
    }

    fn process_line(&mut self, line: &'a [u8]) -> Result<()> {
        match self.state {
            State::Top => {
                if let Some(number) = match_n_0_obj(line) {
                    self.check_obj_id(number)?;
                    self.state = State::InObj;
                } else if line == b"xref\n" {
                    self.xref_offset = self.last_offset;
                    self.state = State::AtXref;
                }
                self.write(line)?;
            }
            State::InObj => {
                self.write(line)?;
                if line == b"stream\n" {
                    self.state = State::InStream;
                    self.stream_start = self.offset;
                } else if line == b"endobj\n" {
                    self.state = State::Top;
                } else if contains(line, b"/Type /ObjStm") {
                    self.state = State::InOstreamDict;
                    self.ostream_id = self.last_obj;
                } else if contains(line, b"/Type /XRef") {
                    self.start_xref_stream()?;
                }
            }
            State::InOstreamDict => {
                if line == b"stream\n" {
                    self.ostream_dict_lcount = self.ostream_discarded.len();
                    self.stream_start = self.offset;
                    self.state = State::InOstreamOffsets;
                } else if line == b"endobj\n" {
                    for discarded in std::mem::take(&mut self.ostream_discarded) {
                        self.write(discarded)?;
                    }
                    self.write(line)?;
                    self.state = State::Top;
                    self.ostream_extends.clear();
                } else {
                    self.ostream_discarded.push(line);
                    if let Some(extends) = match_extends(line) {
                        self.ostream_extends = extends.to_vec();
                    }
                }
            }
            State::InOstreamOffsets => {
                if let Some(number) = match_ostream_obj(line) {
                    self.check_obj_id(number)?;
                    self.stream_start = self.last_offset;
                    self.state = State::InOstreamOuter;
                    self.ostream.push(line);
                } else if line == b"endstream\n" {
                    let discarded = std::mem::take(&mut self.ostream_discarded);
                    let dict_lines = self.ostream_dict_lcount;
                    for l in &discarded[..dict_lines] {
                        self.write(l)?;
                    }
                    self.write(b"stream\n")?;
                    for l in &discarded[dict_lines..] {
                        self.write(l)?;
                    }
                    self.write(line)?;
                    self.stream_length = self.last_offset - self.stream_start;
                    self.state = State::AfterStream;
                    self.ostream_extends.clear();
                    self.ostream_dict_lcount = 0;
                } else {
                    self.ostream_discarded.push(line);
                }
            }
            State::InOstreamOuter => {
                self.adjust_ostream_xref();
                self.ostream_offsets
                    .push(self.last_offset - self.stream_start);
                self.state = State::InOstreamObj;
                self.ostream.push(line);
            }
            State::InOstreamObj => {
                self.ostream.push(line);
                if let Some(number) = match_ostream_obj(line) {
                    self.check_obj_id(number)?;
                    self.state = State::InOstreamOuter;
                } else if line == b"endstream\n" {
                    self.stream_length = self.last_offset - self.stream_start;
                    self.write_ostream()?;
                    self.state = State::InObj;
                }
            }
            State::InXrefStreamDict => {
                if contains(line, b"/Length") || contains(line, b"/W") {
                    // already printed
                } else if contains(line, b"/Size") {
                    let size = 1 + self.xref.len();
                    self.write(b"  /Size ")?;
                    self.write(size.to_string().as_bytes())?;
                    self.write(b"\n")?;
                } else {
                    self.write(line)?;
                }
                if line == b"stream\n" {
                    self.write_xref_stream_data()?;
                    self.state = State::Done;
                }
            }
            State::InStream => {
                if line == b"endstream\n" {
                    self.stream_length = self.last_offset - self.stream_start;
                    self.state = State::AfterStream;
                }
                self.write(line)?;
            }
            State::AfterStream => {
                if line == b"%QDF: ignore_newline\n" {
                    if self.stream_length > 0 {
                        self.stream_length -= 1;
                    }
                } else if let Some(number) = match_n_0_obj(line) {
                    self.check_obj_id(number)?;
                    self.state = State::InLength;
                }
                self.write(line)?;
            }
            State::InLength => {
                if !match_num(line) {
                    return Err(self.fatal(b"expected integer"));
                }
                let new_length = format!("{}\n", self.stream_length);
                self.offset -= line.len() as i64;
                self.offset += new_length.len() as i64;
                self.write(new_length.as_bytes())?;
                self.state = State::Top;
            }
            State::AtXref => {
                let n = self.xref.len();
                self.write(b"0 ")?;
                self.write((1 + n).to_string().as_bytes())?;
                self.write(b"\n0000000000 65535 f \n")?;
                for index in 0..self.xref.len() {
                    let offset = self.xref[index].get_offset()?;
                    self.write(format!("{offset:010}").as_bytes())?;
                    self.write(b" 00000 n \n")?;
                }
                self.state = State::BeforeTrailer;
            }
            State::BeforeTrailer => {
                if line == b"trailer <<\n" {
                    self.write(line)?;
                    self.state = State::InTrailer;
                }
                // no output
            }
            State::InTrailer => {
                if match_size_n(line) {
                    let size = 1 + self.xref.len();
                    self.write(b"  /Size ")?;
                    self.write(size.to_string().as_bytes())?;
                    self.write(b"\n")?;
                } else {
                    self.write(line)?;
                }
                if line == b">>\n" {
                    let xref_offset = self.xref_offset;
                    self.write(b"startxref\n")?;
                    self.write(xref_offset.to_string().as_bytes())?;
                    self.write(b"\n%%EOF\n")?;
                    self.state = State::Done;
                }
            }
            State::Done => {
                // ignore
            }
        }
        Ok(())
    }

    /// The `/Type /XRef` branch of `st_in_obj`.
    fn start_xref_stream(&mut self) -> Result<()> {
        // A `/Type /XRef` line is only seen inside an object, after
        // `checkObjId` recorded that object.
        self.xref_offset = self.xref.last().map_or(0, |entry| entry.field1);
        self.xref_f1_nbytes = 0;
        let mut t = self.xref_offset;
        while t != 0 {
            t >>= 8;
            self.xref_f1_nbytes += 1;
        }
        // Figure out how many bytes we need for ostream index. Make sure we
        // get at least 1 byte even if there are no object streams.
        let mut max_objects: i64 = 1;
        for entry in &self.xref {
            if entry.entry_type == 2 && entry.field2 > max_objects {
                max_objects = entry.field2;
            }
        }
        while max_objects != 0 {
            max_objects >>= 8;
            self.xref_f2_nbytes += 1;
        }
        let esize = 1 + self.xref_f1_nbytes + self.xref_f2_nbytes;
        let xref_size = 1 + self.xref.len();
        let length = xref_size * esize;
        let (f1, f2) = (self.xref_f1_nbytes, self.xref_f2_nbytes);
        self.write(b"  /Length ")?;
        self.write(length.to_string().as_bytes())?;
        self.write(b"\n")?;
        self.write(b"  /W [ 1 ")?;
        self.write(f1.to_string().as_bytes())?;
        self.write(b" ")?;
        self.write(f2.to_string().as_bytes())?;
        self.write(b" ]\n")?;
        self.state = State::InXrefStreamDict;
        Ok(())
    }

    /// The binary payload and tail written at the `stream` line of a
    /// cross-reference stream.
    fn write_xref_stream_data(&mut self) -> Result<()> {
        let (f1_bytes, f2_bytes) = (self.xref_f1_nbytes, self.xref_f2_nbytes);
        self.write_binary(0, 1)?;
        self.write_binary(0, f1_bytes)?;
        self.write_binary(0, f2_bytes)?;
        for index in 0..self.xref.len() {
            let entry = self.xref[index];
            // Both fields of a type 1 or type 2 entry are non-negative.
            let (f1, f2) = if entry.entry_type == 1 {
                (entry.field1 as u64, 0)
            } else {
                (entry.field1 as u64, entry.field2 as u64)
            };
            self.write_binary(u64::from(entry.entry_type), 1)?;
            self.write_binary(f1, f1_bytes)?;
            self.write_binary(f2, f2_bytes)?;
        }
        let xref_offset = self.xref_offset;
        self.write(b"\nendstream\nendobj\n\n")?;
        self.write(b"startxref\n")?;
        self.write(xref_offset.to_string().as_bytes())?;
        self.write(b"\n%%EOF\n")
    }

    fn check_obj_id(&mut self, cur_obj: &[u8]) -> Result<()> {
        let value = stoi(cur_obj)?;
        self.last_obj += 1;
        if value != self.last_obj {
            let message = format!("expected object {}", self.last_obj);
            return Err(self.fatal(message.as_bytes()));
        }
        self.xref.push(XRefEntry {
            entry_type: 1,
            field1: self.last_offset,
            field2: 0,
        });
        Ok(())
    }

    fn adjust_ostream_xref(&mut self) {
        let index = self.ostream_idx;
        self.ostream_idx += 1;
        if let Some(entry) = self.xref.last_mut() {
            *entry = XRefEntry {
                entry_type: 2,
                field1: self.ostream_id,
                field2: index,
            };
        } // cov:ignore: check_obj_id pushed the entry for this object, so the list is never empty here
    }

    fn write_ostream(&mut self) -> Result<()> {
        // `st_in_ostream_outer` pushed an offset before this state was
        // reachable, so the first offset exists.
        let mut first = self.ostream_offsets.first().copied().unwrap_or(0);
        let mut onum = self.ostream_id;
        let mut offsets = String::new();
        let n = self.ostream_offsets.len();
        for &offset in &self.ostream_offsets {
            onum += 1;
            offsets.push_str(&format!("{onum} {}\n", offset - first));
        }
        let mut offset_adjust = offsets.len() as i64;
        first += offset_adjust;
        self.stream_length += offset_adjust;
        let mut dict_data = Vec::new();
        dict_data.extend_from_slice(format!("  /Length {}\n", self.stream_length).as_bytes());
        dict_data.extend_from_slice(format!("  /N {n}\n").as_bytes());
        dict_data.extend_from_slice(format!("  /First {first}\n").as_bytes());
        if !self.ostream_extends.is_empty() {
            dict_data.extend_from_slice(b"  /Extends ");
            dict_data.extend_from_slice(&self.ostream_extends);
            dict_data.push(b'\n');
        }
        dict_data.extend_from_slice(b">>\n");
        offset_adjust += dict_data.len() as i64;
        self.write(&dict_data)?;
        self.write(b"stream\n")?;
        self.write(offsets.as_bytes())?;
        for line in std::mem::take(&mut self.ostream) {
            self.write(line)?;
        }

        for discarded in &self.ostream_discarded {
            self.offset -= discarded.len() as i64;
        }
        self.offset += offset_adjust;

        self.ostream_idx = 0;
        self.ostream_id = 0;
        self.ostream_offsets.clear();
        self.ostream_discarded.clear();
        self.ostream_extends.clear();
        self.ostream_dict_lcount = 0;
        Ok(())
    }

    fn write_binary(&mut self, mut val: u64, bytes: usize) -> Result<()> {
        if bytes > std::mem::size_of::<u64>() {
            return Err(Error::Internal(
                "fix-qdf::writeBinary called with too many bytes".to_owned(),
            ));
        }
        let mut data = vec![0u8; bytes];
        for i in (0..bytes).rev() {
            data[i] = (val & 0xff) as u8;
            val >>= 8;
        }
        self.write(&data)
    }
}

/// Repair a hand-edited QDF file read from `input`, writing the result to
/// `out` as it goes, as qpdf's `fix-qdf` does.
///
/// `filename` names the input in diagnostics; qpdf's tool uses the input
/// path, or `standard input`. On an error, `out` holds the output written
/// before it, as qpdf's tool leaves it.
///
/// # Errors
///
/// * [`Error::SystemBytes`] with qpdf's `<filename>:<line>: expected object
///   N` or `<filename>:<line>: expected integer` diagnostic when object
///   numbers do not run `1..N` in file order or a stream length holder is not
///   a bare integer. qpdf's tool prints these without its program name.
/// * [`Error::System`] (`stoi`) when an object number does not fit in a C
///   `int`, and [`Error::Internal`] when a classic `xref` table would list an
///   object stream member, as qpdf throws.
/// * [`Error::Io`] when writing to `out` fails.
#[doc(alias = "fix-qdf")]
pub fn fix_qdf_to<W: Write + ?Sized>(filename: &[u8], input: &[u8], out: &mut W) -> Result<()> {
    QdfFixer::new(filename, out).process_lines(input)
}

/// Repair a hand-edited QDF file and return the corrected bytes.
///
/// This is [`fix_qdf_to`] with `standard input` as the file name, as qpdf's
/// `fix-qdf` reports input read from standard input.
///
/// # Errors
///
/// As [`fix_qdf_to`].
///
/// # Examples
///
/// ```
/// let qdf = b"%PDF-1.3\n%QDF-1.0\n\n1 0 obj\n<< /Type /Catalog >>\nendobj\n\nxref\n0 2\n\
/// 0000000000 65535 f \n0000000000 00000 n \ntrailer <<\n  /Root 1 0 R\n  /Size 2\n>>\n\
/// startxref\n0\n%%EOF\n";
/// let fixed = flpdf::fix_qdf(qdf).unwrap();
/// assert!(fixed.ends_with(b"startxref\n56\n%%EOF\n"));
/// ```
#[doc(alias = "fix-qdf")]
pub fn fix_qdf(input: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    fix_qdf_to(b"standard input", input, &mut out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matchers_follow_qpdfs_patterns() {
        assert_eq!(match_n_0_obj(b"12 0 obj\n"), Some(&b"12"[..]));
        assert_eq!(match_n_0_obj(b"12 0 obj"), None);
        assert_eq!(match_n_0_obj(b"12 1 obj\n"), None);
        assert_eq!(match_n_0_obj(b" 0 obj\n"), None);
        assert_eq!(
            match_extends(b"  /Extends x /Extends 7 1 R /Extends 12 0 R\n"),
            Some(&b"12 0 R"[..])
        );
        assert_eq!(match_extends(b"  /Extends 12 0 Q\n"), None);
        assert_eq!(
            match_ostream_obj(b"%% Object stream: object 7, index 0\n"),
            Some(&b"7"[..])
        );
        assert_eq!(match_ostream_obj(b"%% Object stream: object x\n"), None);
        assert!(match_num(b"42\n"));
        assert!(!match_num(b"42 \n"));
        assert!(!match_num(b"\n"));
        assert!(match_size_n(b"  /Size 3\n"));
        assert!(!match_size_n(b"  /Size 3 \n"));
        assert!(!match_size_n(b" /Size 3\n"));
    }

    #[test]
    fn rejects_more_than_eight_xref_field_bytes() {
        let mut out = Vec::new();
        let mut fixer = QdfFixer::new(b"in", &mut out);
        let error = fixer.write_binary(0, 9).unwrap_err();
        assert_eq!(
            error.to_string(),
            "fix-qdf::writeBinary called with too many bytes"
        );
    }

    struct FailingWriter;

    impl Write for FailingWriter {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("disk full"))
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn reports_write_failures() {
        assert!(FailingWriter.flush().is_ok());
        let error = fix_qdf_to(b"in", b"%PDF-1.3\n", &mut FailingWriter).unwrap_err();
        assert!(matches!(error, Error::Io(_)), "{error:?}");
    }
}
