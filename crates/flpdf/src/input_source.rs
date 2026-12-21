//! qpdf's `InputSource::findFirst` / `InputSource::findLast` pattern search.
//!
//! qpdf correspondence: `InputSource::findFirst`/`findLast` in `libqpdf/InputSource.cc`.
//!
//! The search runs over flpdf's [`LiveInput`] view of qpdf's `InputSource`
//! (`include/qpdf/InputSource.hh:40-67`); the caller's
//! `InputSource::Finder::check` is a closure that sees the input positioned at
//! the candidate.
//!
//! Every caller that scans the input source for a marker — the header search
//! and `startxref` lookup in `QPDF::parse` (`libqpdf/QPDF.cc:430-447`) and the
//! `endstream`/`endobj` search in `QPDF::recoverStreamLength`
//! (`libqpdf/QPDF.cc:1488-1490`) — goes through this one implementation, as it
//! does in qpdf.

use crate::parser::LiveInput;
use crate::{Error, Result};

/// The usable part of qpdf's `char buf[1025]`; qpdf keeps the last byte only
/// as a NUL guard for its C string functions (`InputSource.cc:53-56`).
pub(crate) const FIND_BUFFER_SIZE: usize = 1024;

/// Port of `InputSource::findFirst` (`libqpdf/InputSource.cc:43-142`).
///
/// Search for `start_chars` starting at `offset`. When `len` is not zero, a
/// candidate must start fewer than `len` bytes after `offset`. For each full
/// match, the input is positioned at the match and `finder` decides whether
/// it is the one; on `true` the input is left wherever `finder` left it. A
/// rejected candidate resumes the search one byte after its start. qpdf reads
/// the input in 1024-byte blocks and rereads from a candidate that straddles
/// the end of a block; this does the same, so `finder` observes the same
/// sequence of candidates.
///
/// # Errors
///
/// Returns [`Error::Internal`] when `start_chars` is empty or longer than the
/// search buffer (qpdf throws `std::logic_error`), and propagates errors from
/// the input and from `finder`.
pub(crate) fn find_first<I, F>(
    input: &mut I,
    start_chars: &[u8],
    offset: u64,
    len: usize,
    mut finder: F,
) -> Result<bool>
where
    I: LiveInput + ?Sized,
    F: FnMut(&mut I) -> Result<bool>,
{
    let start_len = start_chars.len();
    if !(1..=FIND_BUFFER_SIZE).contains(&start_len) {
        return Err(Error::Internal(
            "InputSource::findSource called with too small or too large of a character sequence"
                .into(),
        ));
    }

    let mut buf = [0u8; FIND_BUFFER_SIZE];
    let mut p: Option<usize> = None;
    let mut buf_offset = offset;
    let mut bytes_read = 0usize;

    loop {
        // Read the next block when there is no buffer yet or when fewer than
        // `start_len` bytes remain at `p`; the new block starts at `p`.
        let cur = match p {
            Some(cur) if cur + start_len <= bytes_read => cur,
            previous => {
                if let Some(previous) = previous {
                    buf_offset += previous as u64;
                }
                input.seek(buf_offset)?;
                bytes_read = input.read(&mut buf)?;
                if bytes_read < start_len {
                    return Ok(false);
                }
                0
            }
        };

        // Search for the first character.
        let Some(relative) = buf[cur..bytes_read]
            .iter()
            .position(|byte| *byte == start_chars[0])
        else {
            // Trigger reading the next block.
            p = Some(bytes_read);
            continue;
        };
        let found = cur + relative;
        if len != 0 {
            // Make sure it's in range.
            let relative_offset = found as u64 + (buf_offset - offset);
            if relative_offset >= len as u64 {
                return Ok(false);
            }
        }
        if found + start_len > bytes_read {
            // Not enough bytes left in this block: reread from the candidate
            // on the next pass, which reports EOF if the input ends here.
            p = Some(found);
            continue;
        }
        if buf[found..found + start_len] == *start_chars {
            input.seek(buf_offset + found as u64)?;
            if finder(input)? {
                return Ok(true);
            }
        }
        // This occurrence of the first character wasn't a match. Skip over it
        // and keep searching.
        p = Some(found + 1);
    }
}

/// Port of `InputSource::findLast` (`libqpdf/InputSource.cc:144-165`).
///
/// Repeat [`find_first`] from wherever each accepted candidate left the
/// input, and leave the input at the position the last accepted candidate
/// left it. qpdf computes each remaining length in `size_t`, so with `len`
/// zero it wraps to an effectively unbounded window; this does the same.
///
/// # Errors
///
/// Returns [`Error::System`] when `finder` leaves the input before `offset`
/// (qpdf's `QIntC::to_size` throws `std::range_error`), and propagates errors
/// from [`find_first`].
pub(crate) fn find_last<I, F>(
    input: &mut I,
    start_chars: &[u8],
    offset: u64,
    len: usize,
    mut finder: F,
) -> Result<bool>
where
    I: LiveInput + ?Sized,
    F: FnMut(&mut I) -> Result<bool>,
{
    let mut found = false;
    let mut after_found_offset = 0;
    let mut cur_offset = offset;
    let mut cur_len = len;
    while find_first(input, start_chars, cur_offset, cur_len, &mut finder)? {
        found = true;
        after_found_offset = input.tell()?;
        cur_offset = after_found_offset;
        let consumed = cur_offset
            .checked_sub(offset)
            .and_then(|consumed| usize::try_from(consumed).ok())
            .ok_or_else(|| {
                Error::System("integer out of range converting offset to size_t".into())
            })?;
        cur_len = len.wrapping_sub(consumed);
    }
    if found {
        input.seek(after_found_offset)?;
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::SliceLiveInput;

    /// The 3172-byte buffer of qpdf's `libtests/input_source.cc`.
    fn buffer() -> Vec<u8> {
        (0..3172usize).map(|i| (i & 0xff) as u8).collect()
    }

    /// Read one word token the way `QPDFTokenizer::readToken` does for the
    /// bytes this test uses: skip whitespace, then read up to a delimiter,
    /// whitespace, or EOF, giving back the terminating byte.
    fn read_word(input: &mut SliceLiveInput<'_>) -> Result<Vec<u8>> {
        let mut word = Vec::new();
        while let Some(byte) = input.read_byte()? {
            let stop = crate::tokenizer::is_ws(byte) || crate::tokenizer::is_delimiter(byte);
            if stop && word.is_empty() && crate::tokenizer::is_ws(byte) {
                continue;
            }
            if stop {
                input.unread_byte()?;
                break;
            }
            word.push(byte);
        }
        Ok(word)
    }

    /// The `Finder` of `libtests/input_source.cc`: `potato` followed by the
    /// given word.
    fn potato_then(after: &'static [u8]) -> impl FnMut(&mut SliceLiveInput<'_>) -> Result<bool> {
        move |input| Ok(read_word(input)? == b"potato" && read_word(input)? == after)
    }

    // Ports `libtests/input_source.cc` and its expected output
    // (`libtests/qtest/input_source/input_source.out`, 14 PASS lines).
    #[test]
    fn qpdf_input_source_cases() {
        let mut b = buffer();
        // Straddle block boundaries.
        b[1022..1028].copy_from_slice(b"potato");
        // Overlap so that the first check() would advance past the start of
        // the next match.
        b[2037..2057].copy_from_slice(b"potato potato salad ");

        {
            let mut is = SliceLiveInput::new(&b);
            let mut f = potato_then(b"salad");
            assert!(find_first(&mut is, b"potato", 0, 0, &mut f).unwrap());
            assert!(find_first(&mut is, b"potato", 1100, 945, &mut f).unwrap());
            assert!(find_first(&mut is, b"potato", 2000, 45, &mut f).unwrap());
            assert!(!find_first(&mut is, b"potato", 1100, 944, &mut f).unwrap());
            assert!(!find_first(&mut is, b"potato", 2000, 44, &mut f).unwrap());
            assert!(!find_first(&mut is, b"potato", 2045, 0, &mut f).unwrap());
            assert!(!find_first(&mut is, b"potato", 0, 1, &mut f).unwrap());
        }

        // Put one more right at EOF.
        let size = b.len();
        b[size - 12..].copy_from_slice(b"potato salad");
        {
            let mut is = SliceLiveInput::new(&b);
            let mut f = potato_then(b"salad");
            assert!(find_first(&mut is, b"potato", 3000, 0, &mut f).unwrap());

            find_first(&mut is, b"potato", 0, 0, &mut f).unwrap();
            assert_eq!(is.tell().unwrap(), 2056);
            assert!(find_last(&mut is, b"potato", 0, 0, &mut f).unwrap());
            assert_eq!(is.tell().unwrap(), 3172);
        }

        // Make check() bump into EOF.
        b[size - 6..].copy_from_slice(b"potato");
        {
            let mut is = SliceLiveInput::new(&b);
            let mut f = potato_then(b"salad");
            assert!(!find_first(&mut is, b"potato", 3000, 0, &mut f).unwrap());
            assert!(find_last(&mut is, b"potato", 0, 0, &mut f).unwrap());
            assert_eq!(is.tell().unwrap(), 2056);
        }
    }

    #[test]
    fn start_chars_must_fit_the_search_buffer() {
        let mut is = SliceLiveInput::new(b"abc");
        assert!(matches!(
            find_first(&mut is, b"", 0, 0, |_: &mut SliceLiveInput<'_>| Ok(true)),
            Err(Error::Internal(_))
        ));
        let long = vec![b'a'; FIND_BUFFER_SIZE + 1];
        assert!(matches!(
            find_first(&mut is, &long, 0, 0, |_: &mut SliceLiveInput<'_>| Ok(true)),
            Err(Error::Internal(_))
        ));
        // The largest pattern qpdf accepts is the whole buffer.
        let exact = vec![b'a'; FIND_BUFFER_SIZE];
        let mut is = SliceLiveInput::new(&exact);
        assert!(find_first(&mut is, &exact, 0, 0, |_: &mut SliceLiveInput<'_>| Ok(true)).unwrap());
    }

    #[test]
    fn finder_sees_the_input_at_each_candidate() {
        let bytes = b"xx ab ab ab";
        let mut is = SliceLiveInput::new(bytes);
        let mut seen = Vec::new();
        assert!(
            !find_first(&mut is, b"ab", 0, 0, |input: &mut SliceLiveInput<'_>| {
                seen.push(input.position());
                Ok(false)
            })
            .unwrap()
        );
        assert_eq!(seen, [3, 6, 9]);
        // An input shorter than the pattern is EOF at once.
        let mut is = SliceLiveInput::new(b"a");
        assert!(!find_first(&mut is, b"ab", 0, 0, |_: &mut SliceLiveInput<'_>| Ok(true)).unwrap());
    }

    #[test]
    fn find_last_reports_a_finder_that_moves_before_the_start() {
        let bytes = b"0123456789";
        let mut is = SliceLiveInput::new(bytes);
        let result = find_last(&mut is, b"5", 3, 0, |input: &mut SliceLiveInput<'_>| {
            input.seek(1)?;
            Ok(true)
        });
        assert!(matches!(result, Err(Error::System(_))));
        // With nothing found the input is not moved back.
        let mut is = SliceLiveInput::new(bytes);
        is.seek(7).unwrap();
        assert!(!find_last(&mut is, b"z", 0, 0, |_: &mut SliceLiveInput<'_>| Ok(true)).unwrap());
    }
}
