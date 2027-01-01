//! Provide shared PDF utilities for integer conversion, file identity, and
//! text encoding. Invalid or unrepresentable input is converted to `?` where
//! the corresponding API is lossy; resource lookup, font selection, and
//! password policy remain owned by their respective modules.
//!
//! qpdf correspondence: `QUtil.cc` integer conversion, filesystem identity, and UTF-8 single-byte encoding primitives, used by form appearance generation per `libqpdf/QPDFFormFieldObjectHelper.cc:811-849`.
//!
//!

mod encoding_tables;
mod real;
pub use real::double_to_string;

pub use crate::qpdf_time::{
    get_current_qpdf_time, get_current_time, pdf_time_to_iso8601, pdf_time_to_qpdf_time,
    qpdf_time_to_iso8601, qpdf_time_to_pdf_time, Time,
};
pub(crate) use real::{atof, stod_decimal};

use std::fs::{File, OpenOptions};
use std::path::Path;

/// Return the program name qpdf derives from `argv[0]`.
///
/// This is qpdf's `QUtil::getWhoami` (`libqpdf/QUtil.cc:788-803`): the text
/// after the last `/`, or after the last `\` when there is no `/`, with a
/// trailing `.exe` removed when the remaining name is longer than four bytes.
///
/// # Examples
///
/// ```
/// use flpdf::qutil::get_whoami;
///
/// assert_eq!(get_whoami(b"/usr/bin/qpdf"), b"qpdf");
/// assert_eq!(get_whoami(b"C:\\tools\\qpdf.exe"), b"qpdf");
/// ```
#[must_use]
pub fn get_whoami(argv0: &[u8]) -> &[u8] {
    let separator = argv0
        .iter()
        .rposition(|byte| *byte == b'/')
        .or_else(|| argv0.iter().rposition(|byte| *byte == b'\\'));
    let name = separator.map_or(argv0, |index| &argv0[index + 1..]);
    if name.len() > 4 && name.ends_with(b".exe") {
        &name[..name.len() - 4]
    } else {
        name
    }
}

/// Fill `data` with cryptographically secure random bytes, as qpdf's
/// `QUtil::initializeWithRandomBytes`. The bytes come from the default
/// implementation of [`crate::crypto_provider::CryptoProvider`].
///
/// # Errors
///
/// Returns an error when no crypto implementation can be created or its random
/// source fails.
pub fn initialize_with_random_bytes(data: &mut [u8]) -> crate::Result<()> {
    crate::crypto_provider::CryptoProvider::get_impl()?.provide_random_data(data)
}

/// Return whether two existing paths identify the same filesystem object.
///
/// This is qpdf's `QUtil::same_file` (`libqpdf/QUtil.cc:574-610`): missing or
/// otherwise uninspectable paths are not considered equal, while hard-link
/// and symlink aliases compare by the underlying file identity. On Unix,
/// qpdf compares `stat()` device/inode numbers without opening either path
/// (`libqpdf/QUtil.cc:601-604`); opening first (as the `same_file` crate's
/// path-based comparison does) would block indefinitely on a FIFO
/// destination with no writer yet connected. On Windows qpdf's own
/// comparison opens both paths via `CreateFile`
/// (`libqpdf/QUtil.cc:581-591`), so the `same_file` crate's handle-based
/// comparison matches there.
#[must_use]
pub fn same_file(first: &Path, second: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let (Ok(first_meta), Ok(second_meta)) = (first.metadata(), second.metadata()) else {
            return false;
        };
        first_meta.dev() == second_meta.dev() && first_meta.ino() == second_meta.ino()
    }
    #[cfg(not(unix))]
    {
        same_file::is_same_file(first, second).unwrap_or(false)
    }
}

/// Open a file with qpdf's `QUtil::safe_fopen` error boundary.
///
/// The mode grammar mirrors the portable `fopen` modes qpdf passes here:
/// `r`, `w`, and `a`, optionally followed by `b` and/or `+`. The returned
/// filesystem failure is promoted to `Error::System`, matching qpdf's
/// `QPDFSystemError` rather than leaking a bare `std::io::Error` through a
/// utility consumer.
pub fn safe_fopen(filename: &str, mode: &str) -> crate::Result<File> {
    let mut mode_bytes = mode.bytes();
    let Some(kind) = mode_bytes.next() else {
        return Err(crate::Error::System(format!(
            "open {filename}: invalid fopen mode"
        )));
    };

    let mut plus = false;
    let mut exclusive = false;
    for modifier in mode_bytes {
        match modifier {
            b'b' => {}
            b'+' => plus = true,
            b'x' => exclusive = true,
            _ => {
                return Err(crate::Error::System(format!(
                    "open {filename}: invalid fopen mode"
                )))
            }
        }
    }

    let mut options = OpenOptions::new();
    match kind {
        b'r' => {
            options.read(true);
            if plus {
                options.write(true);
            }
        }
        b'w' => {
            options.write(true);
            if plus {
                options.read(true);
            }
            if exclusive {
                options.create_new(true);
            } else {
                options.create(true).truncate(true);
            }
        }
        b'a' => {
            options.append(true).create(true);
            if plus {
                options.read(true);
            }
            if exclusive {
                options.create_new(true);
            }
        }
        _ => {
            return Err(crate::Error::System(format!(
                "open {filename}: invalid fopen mode"
            )))
        }
    }

    options.open(filename).map_err(|error| {
        crate::Error::System(format!("open {filename}: {}", strerror_text(&error)))
    })
}

/// Create `filename` and open it for reading and writing, failing if anything,
/// including a symbolic link, already exists at that path.
///
/// Mirrors qpdf's `util::create_new_file` (`QUtil.cc:541-578`):
/// `open(O_CREAT | O_EXCL | O_RDWR, 0666)`, with a failure reported as
/// `create <filename>: <strerror>`.
pub(crate) fn create_new_file(filename: &std::path::Path) -> crate::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(filename)
        .map_err(|error| {
            crate::Error::System(format!(
                "create {}: {}",
                filename.display(),
                strerror_text(&error)
            ))
        })
}

/// Render an [`std::io::Error`] using qpdf's portable `strerror`-based
/// wording instead of Rust's own `Display`.
///
/// `QPDFSystemError::createWhat` (`libqpdf/QPDFSystemError.cc:13-29`) formats
/// every qpdf filesystem failure as `strerror(errno)`, which is the same
/// C-runtime text on every host qpdf builds for, including Windows. Rust's
/// `io::Error` `Display` reproduces that same POSIX text on Unix hosts
/// (modulo an appended `(os error N)` suffix `strerror` does not produce,
/// stripped below), but on Windows it instead renders the native Win32
/// `FormatMessage` wording (e.g. "The system cannot find the file
/// specified." for a missing path) rather than the `strerror` text qpdf
/// itself prints there. Map the common kinds to that fixed portable wording
/// first; every kind below was confirmed against a real syscall failure on
/// Unix to already agree with the suffix-stripped `Display` text there, so
/// this changes only the platforms whose native wording diverges from
/// `strerror`. Any qpdf-compatible caller that reports a raw filesystem
/// failure (not just [`safe_fopen`]) should route it through this instead of
/// `io::Error`'s own `Display`.
pub(crate) fn strerror_text(error: &std::io::Error) -> String {
    #[cfg(windows)]
    if let Some(message) = error.raw_os_error().and_then(qpdf_windows_strerror_text) {
        return message.to_owned();
    }

    // A real syscall failure on a `strerror`-rendering host already carries
    // exactly the text qpdf prints, so use it rather than the table below.
    // The table keys on `ErrorKind`, which is coarser than `errno`: `EPERM`
    // and `EACCES` share `PermissionDenied` but print "Operation not
    // permitted" and "Permission denied" respectively, and only the raw code
    // tells them apart. The table still covers synthetic errors carrying no
    // `errno`, and every host whose `Display` is not `strerror`.
    #[cfg(unix)]
    if error.raw_os_error().is_some() {
        return strerror_from_display(error);
    }
    let message = match error.kind() {
        std::io::ErrorKind::NotFound => Some("No such file or directory"),
        std::io::ErrorKind::PermissionDenied => Some("Permission denied"),
        std::io::ErrorKind::AlreadyExists => Some("File exists"),
        std::io::ErrorKind::InvalidInput => Some("Invalid argument"),
        std::io::ErrorKind::IsADirectory => Some("Is a directory"),
        std::io::ErrorKind::NotADirectory => Some("Not a directory"),
        _ => None,
    };
    if let Some(message) = message {
        return message.to_owned();
    }
    strerror_from_display(error)
}

#[cfg(any(test, windows))]
fn qpdf_windows_strerror_text(raw_os_error: i32) -> Option<&'static str> {
    match raw_os_error {
        // Rust preserves Win32 ERROR_NEGATIVE_SEEK (131) for a seek before
        // offset zero; qpdf's MSVC `_fseeki64` path sets errno to EINVAL and
        // QPDFSystemError renders it as "Invalid argument".
        131 => Some("Invalid argument"),
        _ => None,
    }
}

/// Render `error` through its own `Display`, less the ` (os error N)` suffix
/// Rust appends and `strerror` does not.
fn strerror_from_display(error: &std::io::Error) -> String {
    let rendered = error.to_string();
    error
        .raw_os_error()
        .and_then(|code| rendered.strip_suffix(&format!(" (os error {code})")))
        .map_or(rendered.clone(), str::to_owned)
}

/// Format a signed integer using qpdf's supported bases and width rules.
///
/// This is qpdf's `QUtil::int_to_string_base` (`include/qpdf/QUtil.hh:46-48`,
/// `libqpdf/QUtil.cc:294-300,337-350`). Positive lengths prepend zeroes;
/// negative lengths append spaces. Unsupported bases are the qpdf
/// `std::logic_error` boundary and therefore become `Error::Internal`.
pub fn int_to_string_base(number: i64, base: i32, length: i32) -> crate::Result<String> {
    let converted = match base {
        // qpdf formats these through `std::ostringstream << std::setbase(base)
        // << num` (`libqpdf/QUtil.cc:305-310`); C++ streams print a negative
        // integer in octal or hexadecimal as its unsigned two's-complement
        // representation, not as a sign plus magnitude.
        8 => format!("{:o}", number as u64),
        16 => format!("{:x}", number as u64),
        10 => number.to_string(),
        _ => {
            return Err(crate::Error::Internal(
                "int_to_string_base called with unsupported base".to_owned(),
            ))
        }
    };
    Ok(pad_converted_integer(converted, length))
}

/// Format a signed decimal integer using qpdf's width rules.
///
/// This is qpdf's `QUtil::int_to_string` (`libqpdf/QUtil.cc:324-328`), the
/// base-10 form of [`int_to_string_base`]. A positive `length` prepends zeroes
/// up to that width (in front of any sign, so `-5` with length 4 becomes
/// `00-5`); a negative `length` appends spaces.
///
/// # Examples
///
/// ```
/// use flpdf::qutil::int_to_string;
///
/// assert_eq!(int_to_string(7, 3), "007");
/// assert_eq!(int_to_string(7, -3), "7  ");
/// assert_eq!(int_to_string(-5, 4), "00-5");
/// ```
pub fn int_to_string(number: i64, length: i32) -> String {
    pad_converted_integer(number.to_string(), length)
}

/// Apply qpdf's `int_to_string_base_internal` padding to an already
/// converted number (`libqpdf/QUtil.cc:312-320`).
fn pad_converted_integer(mut converted: String, length: i32) -> String {
    let width = length.unsigned_abs() as usize;
    if length > 0 && converted.len() < width {
        let mut padded = String::with_capacity(width);
        padded.extend(std::iter::repeat_n('0', width - converted.len()));
        padded.push_str(&converted);
        converted = padded;
    } else if length < 0 && converted.len() < width {
        converted.extend(std::iter::repeat_n(' ', width - converted.len()));
    }
    converted
}

/// Encode a qpdf Unicode code point as UTF-8 bytes.
///
/// This is qpdf's `QUtil::toUTF8` (`include/qpdf/QUtil.hh:280`,
/// `libqpdf/QUtil.cc:997-1031`). qpdf accepts values through `0x7fffffff`
/// using its historical 1-to-6-byte encoding and reports larger values as a
/// runtime error, which maps to `Error::System` here.
pub fn to_utf8(mut value: u32) -> crate::Result<Vec<u8>> {
    if value > 0x7fff_ffff {
        return Err(crate::Error::System(
            "bounds error in QUtil::toUTF8".to_owned(),
        ));
    }
    if value < 128 {
        return Ok(vec![value as u8]);
    }

    let mut bytes = [0u8; 6];
    let mut cursor = 5usize;
    let mut max_value = 0x3fu8;
    while value > u32::from(max_value) {
        bytes[cursor] = 0x80 | (value as u8 & 0x3f);
        value >>= 6;
        max_value >>= 1;
        // cov:ignore-start: qpdf accepts at most 31-bit values, which cannot exhaust the six-byte buffer
        if cursor == 0 {
            return Err(crate::Error::Internal(
                "QUtil::toUTF8: overflow error".to_owned(),
            ));
        }
        // cov:ignore-end
        cursor -= 1;
    }
    let first = 0xffu32 - (1 + (u32::from(max_value) << 1)) + value;
    bytes[cursor] = u8::try_from(first)
        .map_err(|_| crate::Error::Internal("QUtil::toUTF8: overflow error".to_owned()))?; // cov:ignore: qpdf's bounded encoding keeps the leading byte within u8
    Ok(bytes[cursor..].to_vec())
}

/// The target encodings of qpdf's shared UTF-8 transcoder
/// (`encoding_e`, `libqpdf/QUtil.cc:1431`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Utf16,
    Ascii,
    WinAnsi,
    MacRoman,
    PdfDoc,
}

/// Convert UTF-8 bytes to UTF-16BE with a leading byte order mark.
///
/// Invalid UTF-8 sequences and unrepresentable code points become U+FFFD.
/// This is qpdf's `QUtil::utf8_to_utf16` (`libqpdf/QUtil.cc:1621-1625`).
///
/// # Examples
///
/// ```
/// use flpdf::qutil::utf8_to_utf16;
///
/// assert_eq!(utf8_to_utf16("Aé".as_bytes()), b"\xfe\xff\x00A\x00\xe9");
/// ```
pub fn utf8_to_utf16(input: &[u8]) -> Vec<u8> {
    transcode_utf8(input, Encoding::Utf16)
}

/// Convert UTF-8 bytes to ASCII, replacing unrepresentable code points with `?`.
pub fn utf8_to_ascii(input: &[u8]) -> Vec<u8> {
    transcode_utf8(input, Encoding::Ascii)
}

/// Convert UTF-8 bytes to WinAnsiEncoding bytes, replacing unrepresentable code points with `?`.
pub fn utf8_to_win_ansi(input: &[u8]) -> Vec<u8> {
    transcode_utf8(input, Encoding::WinAnsi)
}

/// Convert UTF-8 bytes to MacRomanEncoding bytes, replacing unrepresentable code points with `?`.
pub fn utf8_to_mac_roman(input: &[u8]) -> Vec<u8> {
    transcode_utf8(input, Encoding::MacRoman)
}

/// Convert UTF-8 bytes to PDFDocEncoding bytes, replacing unrepresentable code points with `?`.
///
/// This is qpdf's `QUtil::utf8_to_pdf_doc` (`libqpdf/QUtil.cc:1646-1650`).
/// Unlike [`utf8_to_ascii`]/[`utf8_to_win_ansi`]/[`utf8_to_mac_roman`],
/// PDFDocEncoding reassigns the control codes `0x18`-`0x1f` and `0x7f` to
/// accent glyphs, so those code points cannot round-trip and are replaced
/// with `?` rather than passed through; `U+00AD` (soft hyphen) is similarly
/// unrepresentable, since PDFDocEncoding omits it. Input whose output would
/// begin with a UTF-16 or UTF-8 byte order mark gets a leading `?` so the
/// result is not mistaken for one (`libqpdf/QUtil.cc:1537-1557`).
pub fn utf8_to_pdf_doc(input: &[u8]) -> Vec<u8> {
    transcode_utf8(input, Encoding::PdfDoc)
}

/// Convert UTF-8 bytes to ASCII, reporting whether every code point was
/// representable.
///
/// This is qpdf's second `QUtil::utf8_to_ascii` overload
/// (`include/qpdf/QUtil.hh:326`, `libqpdf/QUtil.cc:1651-1655`), which returns
/// that flag alongside the bytes; [`utf8_to_ascii`] is the form that discards
/// it. The bytes are identical either way, so a `?` in the output alone
/// cannot distinguish an unrepresentable code point from a literal question
/// mark in the input; only this flag can.
pub fn utf8_to_ascii_checked(input: &[u8]) -> (Vec<u8>, bool) {
    transcode_utf8_with_status(input, Encoding::Ascii)
}

/// Convert UTF-8 bytes to WinAnsiEncoding, reporting whether every code point
/// was representable.
///
/// This is qpdf's second `QUtil::utf8_to_win_ansi` overload
/// (`libqpdf/QUtil.cc:1657-1661`).
pub fn utf8_to_win_ansi_checked(input: &[u8]) -> (Vec<u8>, bool) {
    transcode_utf8_with_status(input, Encoding::WinAnsi)
}

/// Convert UTF-8 bytes to MacRomanEncoding, reporting whether every code
/// point was representable.
///
/// This is qpdf's second `QUtil::utf8_to_mac_roman` overload
/// (`libqpdf/QUtil.cc:1663-1667`).
pub fn utf8_to_mac_roman_checked(input: &[u8]) -> (Vec<u8>, bool) {
    transcode_utf8_with_status(input, Encoding::MacRoman)
}

/// Convert UTF-8 bytes to PDFDocEncoding, reporting whether every code point
/// was representable.
///
/// This is qpdf's second `QUtil::utf8_to_pdf_doc` overload
/// (`include/qpdf/QUtil.hh:332`, `libqpdf/QUtil.cc:1669-1673`).
pub fn utf8_to_pdf_doc_checked(input: &[u8]) -> (Vec<u8>, bool) {
    transcode_utf8_with_status(input, Encoding::PdfDoc)
}

fn transcode_utf8(input: &[u8], encoding: Encoding) -> Vec<u8> {
    transcode_utf8_with_status(input, encoding).0
}

/// The transcoder qpdf's `utf8_to_*` families share, returning both the
/// bytes and whether every code point was representable.
///
/// This is qpdf's static `transcode_utf8` (`libqpdf/QUtil.cc:1527-1612`).
/// qpdf's overloads differ only in whether they discard the flag. The flag is
/// cleared in exactly the places qpdf clears `okay`.
fn transcode_utf8_with_status(input: &[u8], encoding: Encoding) -> (Vec<u8>, bool) {
    let mut okay = true;
    let mut output = Vec::with_capacity(input.len());
    match encoding {
        Encoding::Utf16 => output.extend_from_slice(b"\xfe\xff"),
        Encoding::PdfDoc if pdf_doc_prefix_collides_with_a_bom(input) => {
            // qpdf avoids emitting a PDFDocEncoding string that a reader would
            // mistake for a UTF-16 or UTF-8 BOM by checking the *input*
            // codepoints that would produce one. This check does not consume
            // any input; the flagged codepoints are still transcoded below.
            okay = false;
            output.push(b'?');
        }
        _ => {}
    }
    let mut position = 0;
    while position < input.len() {
        let (codepoint, error) = next_utf8_codepoint(input, &mut position);
        if error {
            okay = false;
            if encoding == Encoding::Utf16 {
                output.extend_from_slice(b"\xff\xfd");
            } else {
                output.push(b'?');
            }
        } else if codepoint < 128 {
            if encoding == Encoding::Utf16 {
                output.extend_from_slice(&to_utf16(codepoint));
            } else if encoding == Encoding::PdfDoc
                && (matches!(codepoint, 0x18..=0x1f) || codepoint == 127)
            {
                okay = false;
                output.push(b'?');
            } else {
                output.push(codepoint as u8);
            }
        } else if encoding == Encoding::Utf16 {
            output.extend_from_slice(&to_utf16(codepoint));
        } else if codepoint == 0xad && encoding == Encoding::PdfDoc {
            okay = false;
            output.push(b'?');
        } else if matches!(encoding, Encoding::WinAnsi | Encoding::PdfDoc)
            && (161..256).contains(&codepoint)
        {
            output.push(codepoint as u8);
        } else {
            let table: &[(u32, u8)] = match encoding {
                Encoding::WinAnsi => &encoding_tables::UNICODE_TO_WIN_ANSI,
                Encoding::MacRoman => &encoding_tables::UNICODE_TO_MAC_ROMAN,
                Encoding::PdfDoc => &encoding_tables::UNICODE_TO_PDF_DOC,
                _ => &[],
            };
            match table.binary_search_by_key(&codepoint, |&(unicode, _)| unicode) {
                Ok(index) => output.push(table[index].1),
                Err(_) => {
                    okay = false;
                    output.push(b'?');
                }
            }
        }
    }
    (output, okay)
}

/// Whether `input`'s leading UTF-8 bytes decode to `U+00FE U+00FF`,
/// `U+00FF U+00FE`, or `U+00EF U+00BB U+00BF`, the three codepoint
/// sequences whose PDFDocEncoding bytes collide with the UTF-16BE BOM, the
/// UTF-16LE BOM, and the UTF-8 BOM respectively (`libqpdf/QUtil.cc:1537-1557`).
fn pdf_doc_prefix_collides_with_a_bom(input: &[u8]) -> bool {
    const FE_FF: &[u8] = &[0xc3, 0xbe, 0xc3, 0xbf];
    const FF_FE: &[u8] = &[0xc3, 0xbf, 0xc3, 0xbe];
    const EF_BB_BF: &[u8] = &[0xc3, 0xaf, 0xc2, 0xbb, 0xc2, 0xbf];
    input.starts_with(FE_FF) || input.starts_with(FF_FE) || input.starts_with(EF_BB_BF)
}

/// Decode the UTF-8 character that starts at `*position`.
///
/// Returns the code point and whether the sequence was malformed; on error
/// the code point is U+FFFD, except that an overlong encoding returns the
/// encoded value. `*position` always advances to the next position that may
/// begin a character. This is qpdf's `QUtil::get_next_utf8_codepoint`
/// (`libqpdf/QUtil.cc:1463-1525`), which accepts qpdf's historical five- and
/// six-byte forms.
///
/// # Errors
///
/// Returns [`Error::Internal`](crate::Error::Internal) when `*position` is
/// not inside `utf8`, which qpdf reports by throwing `std::out_of_range`.
///
/// # Examples
///
/// ```
/// use flpdf::qutil::get_next_utf8_codepoint;
///
/// let text = "aé".as_bytes();
/// let mut position = 0;
/// assert_eq!(get_next_utf8_codepoint(text, &mut position)?, (0x61, false));
/// assert_eq!(get_next_utf8_codepoint(text, &mut position)?, (0xe9, false));
/// assert_eq!(position, text.len());
/// # Ok::<(), flpdf::Error>(())
/// ```
pub fn get_next_utf8_codepoint(utf8: &[u8], position: &mut usize) -> crate::Result<(u32, bool)> {
    if *position >= utf8.len() {
        return Err(crate::Error::Internal(
            "get_next_utf8_codepoint: position is past the end of the string".to_owned(),
        ));
    }
    Ok(next_utf8_codepoint(utf8, position))
}

fn next_utf8_codepoint(input: &[u8], position: &mut usize) -> (u32, bool) {
    let original_position = *position;
    let first = input[*position];
    *position += 1;
    if first < 128 {
        return (u32::from(first), false);
    }

    let mut bytes_needed = 0;
    let mut bit_check = 0x40;
    let mut to_clear = 0x80;
    while first & bit_check != 0 {
        bytes_needed += 1;
        to_clear |= bit_check;
        bit_check >>= 1;
    }
    if !(1..=5).contains(&bytes_needed) || *position + bytes_needed > input.len() {
        return (0xfffd, true);
    }

    let mut codepoint = u32::from(first & !to_clear);
    for _ in 0..bytes_needed {
        *position += 1;
        let byte = input[*position - 1];
        if byte & 0xc0 != 0x80 {
            *position -= 1;
            return (0xfffd, true);
        }
        codepoint = (codepoint << 6) | u32::from(byte & 0x3f);
    }

    let lower_bound = match *position - original_position {
        2 => 1 << 7,
        3 => 1 << 11,
        4 => 1 << 16,
        5 => 1 << 12,
        6 => 1 << 26,
        _ => 0, // cov:ignore: non-ASCII decoder paths have only 2-6-byte total lengths
    };
    (codepoint, lower_bound > 0 && codepoint < lower_bound)
}

/// Encode a Unicode code point as UTF-16BE.
///
/// Surrogate code points and values above U+10FFFF become U+FFFD. This is
/// qpdf's `QUtil::toUTF16` (`libqpdf/QUtil.cc:1041-1067`).
///
/// # Examples
///
/// ```
/// use flpdf::qutil::to_utf16;
///
/// assert_eq!(to_utf16(0x41), b"\x00A");
/// assert_eq!(to_utf16(0x1f600), b"\xd8\x3d\xde\x00");
/// assert_eq!(to_utf16(0xd800), b"\xff\xfd");
/// ```
#[doc(alias = "toUTF16")]
pub fn to_utf16(codepoint: u32) -> Vec<u8> {
    if (0xd800..=0xdfff).contains(&codepoint) {
        b"\xff\xfd".to_vec()
    } else if codepoint <= 0xffff {
        (codepoint as u16).to_be_bytes().to_vec()
    } else if codepoint <= 0x10ffff {
        let value = codepoint - 0x10000;
        let high = (((value & 0xffc00) >> 10) + 0xd800) as u16;
        let low = ((value & 0x3ff) + 0xdc00) as u16;
        let mut result = high.to_be_bytes().to_vec();
        result.extend_from_slice(&low.to_be_bytes());
        result
    } else {
        b"\xff\xfd".to_vec()
    }
}

/// Whether `value` starts with a UTF-16 byte order mark.
///
/// Both `FE FF` (big-endian) and `FF FE` (little-endian) count; the PDF
/// specification only allows big-endian, but qpdf and most readers accept
/// both. This is qpdf's `QUtil::is_utf16` (`libqpdf/QUtil.cc:1675-1682`).
pub fn is_utf16(value: &[u8]) -> bool {
    value.starts_with(b"\xfe\xff") || value.starts_with(b"\xff\xfe")
}

/// Whether `value` starts with the UTF-8 byte order mark `EF BB BF`, which
/// PDF 2.0 allows for explicit UTF-8 text strings.
///
/// This is qpdf's `QUtil::is_explicit_utf8` (`libqpdf/QUtil.cc:1684-1691`).
pub fn is_explicit_utf8(value: &[u8]) -> bool {
    value.starts_with(b"\xef\xbb\xbf")
}

/// Convert UTF-16 bytes to UTF-8.
///
/// A leading byte order mark selects big- or little-endian and is dropped;
/// without one the input is read as big-endian. A trailing odd byte is
/// ignored, an unpaired high surrogate is dropped, and an unpaired low
/// surrogate contributes only its low ten bits. This is qpdf's
/// `QUtil::utf16_to_utf8` (`libqpdf/QUtil.cc:1693-1737`).
///
/// # Examples
///
/// ```
/// use flpdf::qutil::utf16_to_utf8;
///
/// assert_eq!(utf16_to_utf8(b"\xfe\xff\x00A\x00\xe9"), "Aé".as_bytes());
/// assert_eq!(utf16_to_utf8(b"\xff\xfeA\x00"), b"A");
/// ```
pub fn utf16_to_utf8(value: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(value.len());
    let mut codepoint = 0u32;
    let mut start = 0;
    let mut is_le = false;
    if is_utf16(value) {
        is_le = value[0] == 0xff;
        start = 2;
    }
    let mut index = start;
    while index + 1 < value.len() {
        let (msb, lsb) = if is_le {
            (index + 1, index)
        } else {
            (index, index + 1)
        };
        index += 2;
        let bits = (u16::from(value[msb]) << 8) | u16::from(value[lsb]);
        if bits & 0xfc00 == 0xd800 {
            codepoint = 0x10000 + ((u32::from(bits) & 0x3ff) << 10);
            continue;
        } else if bits & 0xfc00 == 0xdc00 {
            codepoint += u32::from(bits) & 0x3ff;
        } else {
            codepoint = u32::from(bits);
        }
        push_utf8(&mut result, codepoint);
        codepoint = 0;
    }
    result
}

/// Append qpdf's `QUtil::toUTF8` encoding of a code point that is known to
/// be at most U+10FFFF, which [`to_utf8`] always accepts.
fn push_utf8(output: &mut Vec<u8>, codepoint: u32) {
    output.extend_from_slice(&to_utf8(codepoint).unwrap_or_default());
}

/// Decode single-byte text through one of qpdf's byte-to-Unicode tables.
fn single_byte_to_utf8(value: &[u8], decode: impl Fn(u8) -> u32) -> Vec<u8> {
    let mut result = Vec::with_capacity(value.len());
    for &byte in value {
        push_utf8(&mut result, decode(byte));
    }
    result
}

/// Convert WinAnsiEncoding bytes to UTF-8.
///
/// Undefined bytes become U+FFFD. This is qpdf's `QUtil::win_ansi_to_utf8`
/// (`libqpdf/QUtil.cc:1739-1753`).
pub fn win_ansi_to_utf8(value: &[u8]) -> Vec<u8> {
    single_byte_to_utf8(value, |byte| match byte {
        128..=160 => u32::from(encoding_tables::WIN_ANSI_TO_UNICODE[usize::from(byte - 128)]),
        _ => u32::from(byte),
    })
}

/// Convert MacRomanEncoding bytes to UTF-8.
///
/// Undefined bytes become U+FFFD. This is qpdf's `QUtil::mac_roman_to_utf8`
/// (`libqpdf/QUtil.cc:1755-1769`).
pub fn mac_roman_to_utf8(value: &[u8]) -> Vec<u8> {
    single_byte_to_utf8(value, |byte| match byte {
        128.. => u32::from(encoding_tables::MAC_ROMAN_TO_UNICODE[usize::from(byte - 128)]),
        _ => u32::from(byte),
    })
}

/// Convert PDFDocEncoding bytes to UTF-8.
///
/// Undefined bytes, including `0xAD`, become U+FFFD. This is qpdf's
/// `QUtil::pdf_doc_to_utf8` (`libqpdf/QUtil.cc:1771-1789`).
///
/// # Examples
///
/// ```
/// use flpdf::qutil::pdf_doc_to_utf8;
///
/// assert_eq!(pdf_doc_to_utf8(b"\x80\xa0"), "•€".as_bytes());
/// ```
pub fn pdf_doc_to_utf8(value: &[u8]) -> Vec<u8> {
    single_byte_to_utf8(value, |byte| match byte {
        127..=160 => u32::from(encoding_tables::PDF_DOC_TO_UNICODE[usize::from(byte - 127)]),
        24..=31 => u32::from(encoding_tables::PDF_DOC_LOW_TO_UNICODE[usize::from(byte - 24)]),
        173 => 0xfffd,
        _ => u32::from(byte),
    })
}

/// Analyze a string's likely encoding.
///
/// Returns `(has_8bit_chars, is_valid_utf8, is_utf16)`. A string with a
/// UTF-16 byte order mark reports `(true, false, true)`. Otherwise
/// `has_8bit_chars` is whether any byte has its high bit set, and
/// `is_valid_utf8` is whether the string is non-trivially valid UTF-8 by
/// qpdf's decoder (so pure ASCII reports `false`). This is qpdf's
/// `QUtil::analyze_encoding` (`libqpdf/QUtil.cc:1791-1818`).
///
/// # Examples
///
/// ```
/// use flpdf::qutil::analyze_encoding;
///
/// assert_eq!(analyze_encoding(b"plain"), (false, false, false));
/// assert_eq!(analyze_encoding("é".as_bytes()), (true, true, false));
/// assert_eq!(analyze_encoding(b"\xe9"), (true, false, false));
/// assert_eq!(analyze_encoding(b"\xfe\xff\x00A"), (true, false, true));
/// ```
pub fn analyze_encoding(value: &[u8]) -> (bool, bool, bool) {
    if is_utf16(value) {
        return (true, false, true);
    }
    let mut has_8bit_chars = false;
    let mut any_errors = false;
    let mut position = 0;
    while position < value.len() {
        let original_position = position;
        let (_, error) = next_utf8_codepoint(value, &mut position);
        any_errors |= error;
        if position - original_position > 1 || value[original_position] & 0x80 != 0 {
            has_8bit_chars = true;
        }
    }
    (has_8bit_chars, has_8bit_chars && !any_errors, false)
}

/// List the strings that `supplied` might have been meant as, if it was
/// encoded in the wrong one of UTF-8, PDFDocEncoding, WinAnsiEncoding, and
/// MacRomanEncoding.
///
/// The original string is always first, and duplicates are removed. qpdf
/// uses this to retry a password that another application may have encoded
/// incorrectly. This is qpdf's `QUtil::possible_repaired_encodings`
/// (`libqpdf/QUtil.cc:1820-1890`).
///
/// # Examples
///
/// ```
/// use flpdf::qutil::possible_repaired_encodings;
///
/// assert_eq!(possible_repaired_encodings(b"ascii"), vec![b"ascii".to_vec()]);
/// let candidates = possible_repaired_encodings("é".as_bytes());
/// assert_eq!(candidates[0], "é".as_bytes());
/// assert!(candidates.contains(&vec![0xe9]));
/// ```
pub fn possible_repaired_encodings(supplied: &[u8]) -> Vec<Vec<u8>> {
    let mut result = vec![supplied.to_vec()];
    let (has_8bit_chars, mut is_valid_utf8, is_utf16) = analyze_encoding(supplied);
    if !has_8bit_chars {
        return result;
    }
    let mut supplied = supplied.to_vec();
    if is_utf16 {
        // Convert to UTF-8 and pretend we got a UTF-8 string.
        is_valid_utf8 = true;
        supplied = utf16_to_utf8(&supplied);
    }
    let mut push_if_representable = |(output, okay): (Vec<u8>, bool)| {
        if okay {
            result.push(output);
        }
    };
    if is_valid_utf8 {
        // Maybe we were given UTF-8 but wanted one of the single-byte encodings.
        push_if_representable(utf8_to_pdf_doc_checked(&supplied));
        push_if_representable(utf8_to_win_ansi_checked(&supplied));
        push_if_representable(utf8_to_mac_roman_checked(&supplied));
    } else {
        // Maybe we were given one of the single-byte encodings but wanted UTF-8.
        let from_pdf_doc = pdf_doc_to_utf8(&supplied);
        let from_win_ansi = win_ansi_to_utf8(&supplied);
        let from_mac_roman = mac_roman_to_utf8(&supplied);
        // Maybe we were given one of the other single-byte encodings but
        // wanted one of the other ones.
        let repaired = [
            utf8_to_win_ansi_checked(&from_pdf_doc),
            utf8_to_mac_roman_checked(&from_pdf_doc),
            utf8_to_pdf_doc_checked(&from_win_ansi),
            utf8_to_mac_roman_checked(&from_win_ansi),
            utf8_to_pdf_doc_checked(&from_mac_roman),
            utf8_to_win_ansi_checked(&from_mac_roman),
        ];
        push_if_representable((from_pdf_doc, true));
        push_if_representable((from_win_ansi, true));
        push_if_representable((from_mac_roman, true));
        for candidate in repaired {
            push_if_representable(candidate);
        }
    }
    let mut deduplicated: Vec<Vec<u8>> = Vec::with_capacity(result.len());
    for candidate in result {
        if !deduplicated.contains(&candidate) {
            deduplicated.push(candidate);
        }
    }
    deduplicated
}

/// Return the lower-case hexadecimal encoding of `input`.
///
/// This is qpdf's `QUtil::hex_encode` (`libqpdf/QUtil.cc:720-731`).
///
/// # Examples
///
/// ```
/// use flpdf::qutil::hex_encode;
///
/// assert_eq!(hex_encode(b"\x01\xab"), "01ab");
/// ```
pub fn hex_encode(input: &[u8]) -> String {
    const HEXCHARS: &[u8; 16] = b"0123456789abcdef";
    let mut result = String::with_capacity(2 * input.len());
    for &byte in input {
        result.push(char::from(HEXCHARS[usize::from(byte >> 4)]));
        result.push(char::from(HEXCHARS[usize::from(byte & 0x0f)]));
    }
    result
}

/// Return `#` followed by the lower-case hexadecimal encoding of `byte`.
///
/// This is qpdf's `QUtil::hex_encode_char` (`include/qpdf/QUtil.hh:537-542`).
pub fn hex_encode_char(byte: u8) -> String {
    let mut result = String::with_capacity(3);
    result.push('#');
    result.push_str(&hex_encode(&[byte]));
    result
}

/// Decode hexadecimal text.
///
/// Digits may be in either case; any other byte is ignored, and an odd
/// trailing digit is treated as if followed by `0`. This is qpdf's
/// `QUtil::hex_decode` (`libqpdf/QUtil.cc:733-755`).
///
/// # Examples
///
/// ```
/// use flpdf::qutil::hex_decode;
///
/// assert_eq!(hex_decode(b"01 AB c"), b"\x01\xab\xc0");
/// ```
pub fn hex_decode(input: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(input.len() / 2 + 1);
    let mut high = None;
    for &byte in input {
        let digit = hex_decode_char(byte);
        if digit < 16 {
            match high.take() {
                Some(high) => result.push((high << 4) | digit),
                None => high = Some(digit),
            }
        }
    }
    if let Some(high) = high {
        result.push(high << 4);
    }
    result
}

/// Decode one hexadecimal digit.
///
/// Returns a value below 16 for a valid digit and a value of at least 16
/// otherwise. This is qpdf's `QUtil::hex_decode_char`
/// (`include/qpdf/QUtil.hh:544-550`).
///
/// # Examples
///
/// ```
/// use flpdf::qutil::hex_decode_char;
///
/// assert_eq!(hex_decode_char(b'b'), 11);
/// assert_eq!(hex_decode_char(b'B'), 11);
/// assert!(hex_decode_char(b'g') >= 16);
/// ```
pub const fn hex_decode_char(digit: u8) -> u8 {
    // qpdf compares a signed `char`, so bytes with the high bit set fall
    // through every range test and return 16.
    match digit {
        b'0'..=b'9' => digit - b'0',
        b'a'..=0x7f => digit - b'a' + 10,
        b'A'..=0x60 => digit - b'A' + 10,
        _ => 16,
    }
}

/// Result of qpdf's `QUtil::string_to_ll` conversion
/// (`libqpdf/QUtil.cc:377-387`). `strtoll` parses a leading decimal prefix;
/// overflow raises `std::range_error`, while input without digits converts to
/// zero. Callers must surface [`Overflow`](QpdfLongLongParse::Overflow) as a
/// fatal error instead of treating it as an absent value.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum QpdfLongLongParse {
    /// No leading digit was found; qpdf's `strtoll` result is zero.
    NoDigits,
    /// qpdf's signed 64-bit conversion would overflow.
    Overflow(String),
    /// The parsed signed 64-bit value.
    Value(i64),
}

/// Parse a decimal prefix with qpdf's `QUtil::string_to_ll` semantics.
pub(crate) fn qpdf_string_to_ll_checked(text: &str) -> QpdfLongLongParse {
    let text = text.split('\0').next().unwrap_or(text);
    let stripped = text.trim_start_matches(|character| {
        matches!(
            character,
            ' ' | '\n' | '\r' | '\t' | '\u{000c}' | '\u{000b}'
        )
    });
    let (negative, digits) = match stripped.as_bytes().first() {
        Some(b'-') => (true, &stripped[1..]),
        Some(b'+') => (false, &stripped[1..]),
        _ => (false, stripped),
    };
    let digits_end = digits
        .bytes()
        .position(|byte| !byte.is_ascii_digit())
        .unwrap_or(digits.len());
    if digits_end == 0 {
        return QpdfLongLongParse::NoDigits;
    }
    let Ok(magnitude) = digits[..digits_end].parse::<u128>() else {
        return QpdfLongLongParse::Overflow(format!(
            "overflow/underflow converting {text} to 64-bit integer"
        ));
    };
    let signed = if negative {
        -(i128::try_from(magnitude).unwrap_or(i128::MAX))
    } else {
        i128::try_from(magnitude).unwrap_or(i128::MAX)
    };
    if signed < i128::from(i64::MIN) || signed > i128::from(i64::MAX) {
        return QpdfLongLongParse::Overflow(format!(
            "overflow/underflow converting {text} to 64-bit integer"
        ));
    }
    QpdfLongLongParse::Value(signed as i64)
}

/// Narrow qpdf's signed 64-bit intermediate through `QIntC::to_int`
/// (`include/qpdf/QIntC.hh:87-109`).
pub(crate) fn qpdf_i64_to_int_checked(value: i64) -> std::result::Result<i32, String> {
    i32::try_from(value).map_err(|_| {
        format!(
            "integer out of range converting {value} from a 8-byte signed type to a 4-byte signed type"
        )
    })
}

/// Narrow an unsigned Rust source position into qpdf's signed `qpdf_offset_t`
/// (`QIntC::to_offset`, `include/qpdf/QIntC.hh:220-224`).
pub(crate) fn qpdf_u64_to_offset_checked(value: u64) -> std::result::Result<i64, String> {
    i64::try_from(value).map_err(|_| {
        format!(
            "integer out of range converting {value} from a 8-byte unsigned type to a 8-byte signed type"
        )
    })
}

/// Convert a Rust source-header position to qpdf's signed `qpdf_offset_t`.
pub(crate) fn qpdf_usize_to_offset_checked(value: usize) -> std::result::Result<i64, String> {
    i64::try_from(value).map_err(|_| {
        format!(
            "integer out of range converting {value} from a {}-byte unsigned type to a 8-byte signed type",
            std::mem::size_of::<usize>()
        )
    })
}

/// Result of qpdf's two-stage decimal-integer conversion
/// (`QUtil::string_to_int`, `libqpdf/QUtil.cc:389-393`): `string_to_ll`
/// parses a leading digit run into an i64, then `QIntC::to_int` narrows that
/// value to i32. Both stages throw an uncaught `std::range_error` on overflow;
/// callers must surface [`Overflow`](QpdfIntParse::Overflow) as a fatal error
/// rather than silently treating it as absent or mismatched.
///
/// [`NoDigits`](QpdfIntParse::NoDigits) represents qpdf's `strtoll` result of
/// zero when the input has no leading digit run. Callers with a shape
/// precondition may treat that as impossible; unchecked qpdf callers use it as
/// the numeric zero.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum QpdfIntParse {
    /// No leading digit was found; qpdf's `strtoll` result is zero.
    NoDigits,
    /// qpdf's 64-bit parse or i32 narrowing would overflow.
    Overflow(String),
    /// The parsed value after qpdf's i32 narrowing stage.
    Value(i32),
}

/// Parse a decimal prefix with qpdf's `QUtil::string_to_int` semantics.
pub(crate) fn qpdf_string_to_int_checked(text: &str) -> QpdfIntParse {
    match qpdf_string_to_ll_checked(text) {
        QpdfLongLongParse::NoDigits => QpdfIntParse::NoDigits,
        QpdfLongLongParse::Overflow(message) => QpdfIntParse::Overflow(message),
        QpdfLongLongParse::Value(value) => match qpdf_i64_to_int_checked(value) {
            Ok(value) => QpdfIntParse::Value(value),
            Err(message) => QpdfIntParse::Overflow(message),
        },
    }
}

/// Narrow qpdf's `size_t` page count through `QIntC::to_int` semantics.
///
/// qpdf uses this conversion in `QPDFJob::handleRotations`
/// (`libqpdf/QPDFJob.cc:2638`) before calling `QUtil::parse_numrange`; the
/// checked failure is a runtime error, not a saturating or placeholder value.
pub fn qpdf_size_to_int(value: usize) -> crate::Result<i32> {
    i32::try_from(value).map_err(|_| {
        crate::Error::System(format!(
            "integer out of range converting {value} from a {}-byte unsigned type to a {}-byte signed type",
            std::mem::size_of::<usize>(),
            std::mem::size_of::<i32>()
        ))
    })
}

/// Parse qpdf's numeric page-range language.
///
/// This is the byte-oriented counterpart of `QUtil::parse_numrange`
/// (`libqpdf/QUtil.cc:1304-1429`, `include/qpdf/QUtil.hh:464`). qpdf receives a
/// NUL-terminated `char const*`, so the input is truncated at the first NUL;
/// retaining bytes here also keeps qpdf's runtime diagnostic payload intact at
/// the job/CLI boundary. `max == 0` performs syntax-only validation, while a
/// positive max performs qpdf's 1-based range checks. Non-positive maxima are
/// intentionally not rejected because qpdf gates those checks on `max > 0`.
pub fn parse_numrange(range: &[u8], max: i32) -> crate::Result<Vec<i32>> {
    let range = &range[..range
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(range.len())];
    let mut range_end = range.len();
    let mut skip = 1usize;
    let mut start_idx = 0usize;
    if let Some(colon) = range.iter().position(|&byte| byte == b':') {
        if &range[colon..] == b":odd" {
            skip = 2;
        } else if &range[colon..] == b":even" {
            skip = 2;
            start_idx = 1;
        } else {
            return Err(numrange_error(range, colon, b"expected :even or :odd"));
        }
        range_end = colon;
    }

    let mut result = Vec::new();
    let mut last_group = Vec::new();
    let mut cursor = 0usize;
    let mut first = true;
    while cursor != range_end {
        let group_end = range[cursor..range_end]
            .iter()
            .position(|&byte| byte == b',')
            .map_or(range_end, |offset| cursor + offset);
        let group = &range[cursor..group_end];
        let Some(group_match) = capture_numrange_group(group) else {
            return Err(numrange_error(range, cursor, b"invalid range syntax"));
        };
        if first && group_match.is_exclude {
            return Err(numrange_error(
                range,
                cursor,
                b"first range group may not be an exclusion",
            ));
        }
        first = false;

        let first_num = parse_numrange_integer(range, cursor, group_match.first, max)?;
        let last_num = group_match
            .last
            .map(|last| parse_numrange_integer(range, cursor, last, max))
            .transpose()?;
        let is_span = last_num.is_some();
        let last_num = last_num.unwrap_or_default();

        if group_match.is_exclude {
            let work = populate_numrange_group(first_num, is_span, last_num)?;
            let mut exclusions = std::collections::BTreeSet::new();
            exclusions.extend(work.iter().copied());
            let previous = std::mem::take(&mut last_group);
            last_group.extend(previous.into_iter().filter(|n| !exclusions.contains(n)));
        } else {
            result.append(&mut last_group);
            last_group = populate_numrange_group(first_num, is_span, last_num)?;
        }

        cursor = group_end;
        if cursor < range_end && range[cursor] == b',' {
            cursor += 1;
            if cursor == range_end {
                return Err(numrange_error(range, cursor, b"trailing comma"));
            }
        }
    }
    result.append(&mut last_group);
    if skip == 1 {
        return Ok(result);
    }
    Ok(result.into_iter().skip(start_idx).step_by(skip).collect())
}

struct NumrangeGroup<'a> {
    is_exclude: bool,
    first: &'a [u8],
    last: Option<&'a [u8]>,
}

fn capture_numrange_group(group: &[u8]) -> Option<NumrangeGroup<'_>> {
    let is_exclude = group.first() == Some(&b'x');
    let mut position = usize::from(is_exclude);
    let first_start = position;
    position = capture_numrange_endpoint(group, position)?;
    let first = &group[first_start..position];
    let last = if group.get(position) == Some(&b'-') {
        position += 1;
        let last_start = position;
        position = capture_numrange_endpoint(group, position)?;
        Some(&group[last_start..position])
    } else {
        None
    };
    (position == group.len()).then_some(NumrangeGroup {
        is_exclude,
        first,
        last,
    })
}

fn capture_numrange_endpoint(group: &[u8], mut position: usize) -> Option<usize> {
    if group.get(position) == Some(&b'z') {
        return Some(position + 1);
    }
    if group.get(position) == Some(&b'r') {
        position += 1;
    }
    let start = position;
    while group
        .get(position)
        .is_some_and(|byte| byte.is_ascii_digit())
    {
        position += 1;
    }
    (position != start).then_some(position)
}

fn parse_numrange_integer(
    input: &[u8],
    offset: usize,
    endpoint: &[u8],
    max: i32,
) -> crate::Result<i32> {
    if endpoint == b"z" {
        return check_numrange_value(input, offset, max, max);
    }
    let from_end = endpoint.first() == Some(&b'r');
    let digits = if from_end { &endpoint[1..] } else { endpoint };
    let text = std::str::from_utf8(digits)
        .map_err(|_| numrange_error(input, offset, b"invalid range syntax"))?;
    let number = match qpdf_string_to_int_checked(text) {
        QpdfIntParse::Value(value) if value != 0 => value,
        QpdfIntParse::Overflow(message) => {
            return Err(numrange_error(input, offset, message.as_bytes()));
        }
        QpdfIntParse::Value(_) | QpdfIntParse::NoDigits => 0,
    };
    let value = if from_end {
        max.wrapping_add(1).wrapping_sub(number)
    } else {
        number
    };
    check_numrange_value(input, offset, value, max)
}

fn check_numrange_value(input: &[u8], offset: usize, value: i32, max: i32) -> crate::Result<i32> {
    if max > 0 && (value < 1 || value > max) {
        return Err(numrange_error(
            input,
            offset,
            format!("number {value} out of range").as_bytes(),
        ));
    }
    Ok(value)
}

fn populate_numrange_group(first: i32, is_span: bool, last: i32) -> crate::Result<Vec<i32>> {
    let mut group = Vec::new();
    try_push_numrange_value(&mut group, first)?;
    if is_span {
        if first > last {
            for value in (last..first).rev() {
                try_push_numrange_value(&mut group, value)?;
            }
        } else if first < last {
            for value in (first + 1)..=last {
                try_push_numrange_value(&mut group, value)?;
            }
        }
    }
    Ok(group)
}

/// Push one eagerly materialized range value without allowing Rust's global
/// allocator to abort the process. qpdf's vector growth throws `std::bad_alloc`,
/// which its CLI catches as an ordinary exit-2 error (`QUtil.cc:1328-1340`,
/// `qpdf/qpdf.cc:32-43`).
fn try_push_numrange_value(group: &mut Vec<i32>, value: i32) -> crate::Result<()> {
    group
        .try_reserve(1)
        .map_err(|_| crate::Error::System("std::bad_alloc".to_owned()))?;
    group.push(value);
    Ok(())
}

fn numrange_error(input: &[u8], offset: usize, detail: &[u8]) -> crate::Error {
    let offset = offset.min(input.len());
    let mut message = b"error at * in numeric range ".to_vec();
    message.extend_from_slice(&input[..offset]);
    message.push(b'*');
    message.extend_from_slice(&input[offset..]);
    message.extend_from_slice(b": ");
    message.extend_from_slice(detail);
    crate::Error::SystemBytes(message)
}

#[cfg(test)]
mod tests {
    use super::{
        int_to_string_base, parse_numrange, qpdf_i64_to_int_checked, qpdf_size_to_int,
        qpdf_string_to_int_checked, qpdf_string_to_ll_checked, qpdf_u64_to_offset_checked,
        qpdf_usize_to_offset_checked, qpdf_windows_strerror_text, safe_fopen, same_file,
        strerror_text, to_utf8, utf8_to_ascii, utf8_to_ascii_checked, utf8_to_mac_roman,
        utf8_to_pdf_doc, utf8_to_pdf_doc_checked, utf8_to_win_ansi, QpdfIntParse,
        QpdfLongLongParse,
    };
    use std::io::{Read, Write};

    #[test]
    fn int_to_string_pads_like_qpdf() {
        assert_eq!(super::int_to_string(42, 0), "42");
        assert_eq!(super::int_to_string(42, 5), "00042");
        assert_eq!(super::int_to_string(42, -5), "42   ");
        assert_eq!(super::int_to_string(-42, 5), "00-42");
        assert_eq!(super::int_to_string(12345, 2), "12345");
    }

    #[test]
    fn utf8_to_utf16_adds_a_bom_and_replaces_errors() {
        use super::utf8_to_utf16;
        assert_eq!(utf8_to_utf16(b""), b"\xfe\xff");
        assert_eq!(
            utf8_to_utf16("A\u{e9}\u{1f600}".as_bytes()),
            b"\xfe\xff\x00A\x00\xe9\xd8\x3d\xde\x00"
        );
        // An invalid byte and a UTF-8-encoded surrogate both become U+FFFD.
        assert_eq!(
            utf8_to_utf16(b"\xff\xed\xa0\x80"),
            b"\xfe\xff\xff\xfd\xff\xfd"
        );
    }

    #[test]
    fn to_utf16_replaces_out_of_range_values() {
        use super::to_utf16;
        assert_eq!(to_utf16(0xffff), b"\xff\xff");
        assert_eq!(to_utf16(0x10ffff), b"\xdb\xff\xdf\xff");
        assert_eq!(to_utf16(0xdfff), b"\xff\xfd");
        assert_eq!(to_utf16(0x110000), b"\xff\xfd");
    }

    #[test]
    fn get_next_utf8_codepoint_reports_errors_and_bounds() {
        use super::get_next_utf8_codepoint;
        let mut position = 0;
        assert_eq!(
            get_next_utf8_codepoint(b"\xc3(", &mut position).unwrap(),
            (0xfffd, true)
        );
        assert_eq!(position, 1);
        // Overlong encodings return the encoded value with the error flag set.
        let mut position = 0;
        assert_eq!(
            get_next_utf8_codepoint(b"\xc1\x81", &mut position).unwrap(),
            (0x41, true)
        );
        let mut position = 2;
        assert!(matches!(
            get_next_utf8_codepoint(b"ab", &mut position),
            Err(crate::Error::Internal(_))
        ));
    }

    #[test]
    fn utf16_to_utf8_matches_qpdfs_surrogate_handling() {
        use super::utf16_to_utf8;
        assert_eq!(
            utf16_to_utf8(b"\xfe\xff\x00A\xd8\x3d\xde\x00"),
            "A\u{1f600}".as_bytes()
        );
        assert_eq!(utf16_to_utf8(b"\xff\xfeA\x00"), b"A");
        assert_eq!(utf16_to_utf8(b"\x00A\x00"), b"A");
        // A high surrogate followed by a non-surrogate is dropped.
        assert_eq!(utf16_to_utf8(b"\xd8\x00\x00B"), b"B");
        // An unpaired low surrogate contributes its low ten bits.
        assert_eq!(utf16_to_utf8(b"\xdc\x41"), b"A");
    }

    #[test]
    fn single_byte_decoders_follow_qpdfs_tables() {
        use super::{mac_roman_to_utf8, pdf_doc_to_utf8, win_ansi_to_utf8};
        assert_eq!(
            win_ansi_to_utf8(b"a\x80\x81\xa0\xe9"),
            "a\u{20ac}\u{fffd}\u{a0}\u{e9}".as_bytes()
        );
        assert_eq!(mac_roman_to_utf8(b"a\x80\xff"), "a\u{c4}\u{2c7}".as_bytes());
        assert_eq!(
            pdf_doc_to_utf8(b"\x18\x7f\x80\x9f\xa0\xad\xe9"),
            "\u{2d8}\u{fffd}\u{2022}\u{fffd}\u{20ac}\u{fffd}\u{e9}".as_bytes()
        );
    }

    #[test]
    fn every_qpdf_encode_table_entry_round_trips() {
        use super::encoding_tables::{
            UNICODE_TO_MAC_ROMAN, UNICODE_TO_PDF_DOC, UNICODE_TO_WIN_ANSI,
        };
        use super::{
            mac_roman_to_utf8, pdf_doc_to_utf8, to_utf8, utf8_to_mac_roman_checked,
            utf8_to_pdf_doc_checked, utf8_to_win_ansi_checked, win_ansi_to_utf8,
        };
        for &(codepoint, byte) in &UNICODE_TO_WIN_ANSI {
            let utf8 = to_utf8(codepoint).unwrap();
            assert_eq!(utf8_to_win_ansi_checked(&utf8), (vec![byte], true));
            assert_eq!(win_ansi_to_utf8(&[byte]), utf8);
        }
        for &(codepoint, byte) in &UNICODE_TO_MAC_ROMAN {
            let utf8 = to_utf8(codepoint).unwrap();
            assert_eq!(utf8_to_mac_roman_checked(&utf8), (vec![byte], true));
            assert_eq!(mac_roman_to_utf8(&[byte]), utf8);
        }
        for &(codepoint, byte) in &UNICODE_TO_PDF_DOC {
            let utf8 = to_utf8(codepoint).unwrap();
            assert_eq!(utf8_to_pdf_doc_checked(&utf8), (vec![byte], true));
            if codepoint != 0xfffd {
                assert_eq!(pdf_doc_to_utf8(&[byte]), utf8);
            }
        }
        assert_eq!(
            utf8_to_mac_roman_checked("\u{2603}".as_bytes()),
            (b"?".to_vec(), false)
        );
        assert_eq!(
            utf8_to_win_ansi_checked("\u{2603}".as_bytes()),
            (b"?".to_vec(), false)
        );
    }

    #[test]
    fn analyze_encoding_uses_qpdfs_utf8_decoder() {
        use super::analyze_encoding;
        assert_eq!(analyze_encoding(b""), (false, false, false));
        assert_eq!(analyze_encoding(b"\xff\xfe"), (true, false, true));
        // qpdf's decoder treats a UTF-8-encoded surrogate as valid.
        assert_eq!(analyze_encoding(b"\xed\xa0\x80"), (true, true, false));
        assert_eq!(analyze_encoding(b"ok\xc3"), (true, false, false));
    }

    #[test]
    fn possible_repaired_encodings_matches_qpdf_order() {
        use super::possible_repaired_encodings;
        assert_eq!(
            possible_repaired_encodings("caf\u{e9}".as_bytes()),
            vec![
                "caf\u{e9}".as_bytes().to_vec(),
                b"caf\xe9".to_vec(),
                b"caf\x8e".to_vec(),
            ]
        );
        assert_eq!(
            possible_repaired_encodings(b"caf\xe9"),
            vec![
                b"caf\xe9".to_vec(),
                "caf\u{e9}".as_bytes().to_vec(),
                "caf\u{c8}".as_bytes().to_vec(),
                b"caf\x8e".to_vec(),
                b"caf\xc8".to_vec(),
            ]
        );
        // UTF-16 input is converted to UTF-8 first.
        assert_eq!(
            possible_repaired_encodings(b"\xfe\xff\x00\xe9"),
            vec![
                b"\xfe\xff\x00\xe9".to_vec(),
                b"\xe9".to_vec(),
                b"\x8e".to_vec()
            ]
        );
    }

    #[test]
    fn hex_helpers_match_qpdf() {
        use super::{hex_decode, hex_decode_char, hex_encode, hex_encode_char};
        assert_eq!(hex_encode(b""), "");
        assert_eq!(hex_encode(b"\x00\x7f\xff"), "007fff");
        assert_eq!(hex_encode_char(b'/'), "#2f");
        assert_eq!(hex_decode(b"zA-1"), vec![0xa1]);
        assert_eq!(hex_decode(b"F"), vec![0xf0]);
        assert_eq!(hex_decode(b""), Vec::<u8>::new());
        assert_eq!(hex_decode_char(b'0'), 0);
        assert_eq!(hex_decode_char(b'f'), 15);
        assert_eq!(hex_decode_char(b'F'), 15);
        assert_eq!(hex_decode_char(b'z'), 35);
        assert_eq!(hex_decode_char(b'Z'), 35);
        assert_eq!(hex_decode_char(b':'), 16);
        assert_eq!(hex_decode_char(0xe9), 16);
    }

    #[test]
    fn to_utf8_matches_qpdf_for_ascii_and_multibyte_values() {
        assert_eq!(to_utf8(0x41).unwrap(), b"A");
        assert_eq!(to_utf8(0x20ac).unwrap(), vec![0xe2, 0x82, 0xac]);
        assert_eq!(
            to_utf8(0x7fff_ffff).unwrap(),
            vec![0xfd, 0xbf, 0xbf, 0xbf, 0xbf, 0xbf]
        );
    }

    #[test]
    fn to_utf8_rejects_values_above_qpdfs_31_bit_limit() {
        let error = to_utf8(0xffff_ffff).expect_err("qpdf rejects values above 0x7fffffff");

        assert!(
            matches!(error, crate::Error::System(message) if message == "bounds error in QUtil::toUTF8")
        );
    }

    #[test]
    fn int_to_string_base_matches_qpdf_bases_and_widths() {
        assert_eq!(int_to_string_base(42, 8, 0).unwrap(), "52");
        assert_eq!(int_to_string_base(42, 10, 4).unwrap(), "0042");
        // `std::ostringstream << std::hex << -42LL` prints the unsigned
        // two's-complement representation.
        assert_eq!(int_to_string_base(-42, 16, 0).unwrap(), "ffffffffffffffd6");
        assert_eq!(
            int_to_string_base(-8, 8, 0).unwrap(),
            "1777777777777777777770"
        );
        assert_eq!(int_to_string_base(-42, 10, 0).unwrap(), "-42");
        assert_eq!(int_to_string_base(42, 10, -4).unwrap(), "42  ");
    }

    #[test]
    fn int_to_string_base_rejects_an_unsupported_base_as_a_logic_error() {
        let error = int_to_string_base(0, 12, 0).expect_err("base 12 is not supported by qpdf");

        assert!(
            matches!(error, crate::Error::Internal(message) if message == "int_to_string_base called with unsupported base")
        );
    }

    #[test]
    fn safe_fopen_missing_path_is_a_qpdf_system_error() {
        let error = safe_fopen("/definitely/not/a/flpdf/file", "rb")
            .expect_err("opening a missing path must fail");

        assert!(
            matches!(&error, crate::Error::System(message) if message.starts_with("open /definitely/not/a/flpdf/file: "))
        );
        #[cfg(unix)]
        assert!(
            matches!(&error, crate::Error::System(message) if message == "open /definitely/not/a/flpdf/file: No such file or directory"),
            "qpdf renders strerror without Rust's os-error suffix: {error:?}"
        );
    }

    /// `strerror_text` only strips Rust's `(os error N)` suffix when the
    /// failure carries a raw OS error code (`raw_os_error()`); a
    /// constructed [`std::io::Error`] without one (e.g. `Error::other`) has
    /// no such suffix to strip, and the text must pass through unchanged.
    #[cfg(unix)]
    #[test]
    fn create_new_file_reports_an_existing_file_as_qpdf_does() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("taken");
        super::create_new_file(&path).expect("the first create succeeds");
        let error = super::create_new_file(&path).expect_err("the file exists");
        assert!(matches!(
            error,
            crate::Error::System(message)
                if message == format!("create {}: File exists", path.display())
        ));
    }

    #[test]
    fn strerror_text_passes_through_an_error_without_a_raw_os_code() {
        let error = std::io::Error::other("custom failure");
        assert_eq!(strerror_text(&error), "custom failure");
    }

    /// `strerror_text` maps qpdf's common `strerror(errno)` kinds to fixed
    /// portable wording rather than `std::io::Error`'s platform-native
    /// `Display` (`QPDFSystemError::createWhat`, `QPDFSystemError.cc:13-29`).
    /// A synthetic [`std::io::Error::from`] carries no `raw_os_error()`, so
    /// this specifically exercises the `ErrorKind` match arms rather than
    /// the suffix-stripped `Display` fallback -- the fallback path a real
    /// syscall failure exercises is covered separately by
    /// `safe_fopen_missing_path_is_a_qpdf_system_error` on Unix.
    /// `ErrorKind` is coarser than `errno`: `EPERM` and `EACCES` both map to
    /// `PermissionDenied`, but `strerror` prints "Operation not permitted"
    /// for the first and "Permission denied" for the second, and qpdf prints
    /// whichever `strerror(errno)` returns. A real syscall failure carries
    /// the raw code, so it must not be flattened through the `ErrorKind`
    /// table.
    #[cfg(unix)]
    #[test]
    fn strerror_text_keeps_errno_wording_that_error_kind_cannot_distinguish() {
        for (code, expected) in [
            (libc_eperm(), "Operation not permitted"),
            (libc_eacces(), "Permission denied"),
        ] {
            let error = std::io::Error::from_raw_os_error(code);
            assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
            assert_eq!(strerror_text(&error), expected, "errno {code}");
        }
    }

    #[cfg(unix)]
    fn libc_eperm() -> i32 {
        1
    }

    #[cfg(unix)]
    fn libc_eacces() -> i32 {
        13
    }

    #[test]
    fn strerror_text_maps_common_error_kinds_to_qpdf_wording() {
        for (kind, expected) in [
            (std::io::ErrorKind::NotFound, "No such file or directory"),
            (std::io::ErrorKind::PermissionDenied, "Permission denied"),
            (std::io::ErrorKind::AlreadyExists, "File exists"),
            (std::io::ErrorKind::InvalidInput, "Invalid argument"),
            (std::io::ErrorKind::IsADirectory, "Is a directory"),
            (std::io::ErrorKind::NotADirectory, "Not a directory"),
        ] {
            assert_eq!(strerror_text(&std::io::Error::from(kind)), expected);
        }
    }

    #[test]
    fn qpdf_windows_negative_seek_code_uses_einval_wording() {
        assert_eq!(
            qpdf_windows_strerror_text(131),
            Some("Invalid argument"),
            "Win32 ERROR_NEGATIVE_SEEK maps to qpdf's MSVC EINVAL text"
        );
        assert_eq!(qpdf_windows_strerror_text(87), None);
    }

    #[cfg(windows)]
    #[test]
    fn strerror_text_maps_windows_negative_seek_to_qpdf_wording() {
        assert_eq!(
            strerror_text(&std::io::Error::from_raw_os_error(131)),
            "Invalid argument"
        );
    }

    #[test]
    fn safe_fopen_supports_qpdf_read_write_modes() {
        let directory = tempfile::tempdir().expect("create temporary directory");
        let path = directory.path().join("safe-fopen.pdf");
        let path = path.to_str().expect("temporary path is UTF-8");

        let mut writer = safe_fopen(path, "wb").expect("open file for writing");
        writer.write_all(b"first").expect("write first chunk");
        drop(writer);

        let mut appender = safe_fopen(path, "ab").expect("open file for appending");
        appender
            .write_all(b" second")
            .expect("write appended chunk");
        drop(appender);

        let mut append_plus = safe_fopen(path, "a+").expect("open plus append mode");
        append_plus
            .write_all(b" third")
            .expect("write plus append chunk");
        drop(append_plus);

        let mut reader = safe_fopen(path, "rb").expect("open file for reading");
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).expect("read file");
        assert_eq!(bytes, b"first second third");
    }

    #[test]
    fn safe_fopen_covers_plus_exclusive_and_invalid_modes() {
        let directory = tempfile::tempdir().expect("create temporary directory");
        let plus_path = directory.path().join("plus");
        let plus_path = plus_path.to_str().expect("temporary path is UTF-8");
        let mut writer = safe_fopen(plus_path, "w+").expect("open plus write mode");
        writer.write_all(b"plus").expect("write plus-mode data");
        drop(writer);
        let _reader = safe_fopen(plus_path, "r+").expect("open plus read mode");

        let exclusive_path = directory.path().join("exclusive");
        let exclusive_path = exclusive_path.to_str().expect("temporary path is UTF-8");
        let _exclusive = safe_fopen(exclusive_path, "wx").expect("create exclusive file");
        assert!(safe_fopen(exclusive_path, "wx").is_err());

        let append_exclusive_path = directory.path().join("append-exclusive");
        let append_exclusive_path = append_exclusive_path
            .to_str()
            .expect("temporary path is UTF-8");
        let _append_exclusive =
            safe_fopen(append_exclusive_path, "ax").expect("create append-exclusive file");

        assert!(safe_fopen(plus_path, "").is_err());
        assert!(safe_fopen(plus_path, "r?").is_err());
        assert!(safe_fopen(plus_path, "z").is_err());
    }

    #[test]
    fn qpdf_string_to_ll_checked_matches_strtoll_prefix_rules() {
        assert_eq!(qpdf_string_to_ll_checked(""), QpdfLongLongParse::NoDigits);
        assert_eq!(qpdf_string_to_ll_checked("-"), QpdfLongLongParse::NoDigits);
        assert_eq!(
            qpdf_string_to_ll_checked("-42"),
            QpdfLongLongParse::Value(-42)
        );
        assert_eq!(
            qpdf_string_to_ll_checked("-9223372036854775808"),
            QpdfLongLongParse::Value(i64::MIN)
        );
        assert_eq!(
            qpdf_string_to_ll_checked("9223372036854775807"),
            QpdfLongLongParse::Value(i64::MAX)
        );
        assert_eq!(
            qpdf_string_to_ll_checked("  +42trailing"),
            QpdfLongLongParse::Value(42)
        );
        assert_eq!(
            qpdf_string_to_ll_checked("42\0not-a-number"),
            QpdfLongLongParse::Value(42)
        );
    }

    #[test]
    fn qpdf_string_to_ll_checked_reports_signed_64_bit_overflow() {
        for text in ["9223372036854775808", "-9223372036854775809"] {
            assert_eq!(
                qpdf_string_to_ll_checked(text),
                QpdfLongLongParse::Overflow(format!(
                    "overflow/underflow converting {text} to 64-bit integer"
                ))
            );
        }
    }

    #[test]
    fn qpdf_i64_to_int_checked_matches_qintc_signed_narrowing() {
        assert_eq!(qpdf_i64_to_int_checked(42).unwrap(), 42);
        assert_eq!(
            qpdf_i64_to_int_checked(2_147_483_648).unwrap_err(),
            "integer out of range converting 2147483648 from a 8-byte signed type to a 4-byte signed type"
        );
    }

    #[test]
    fn qpdf_unsigned_positions_narrow_to_signed_offset_like_qintc() {
        assert_eq!(qpdf_u64_to_offset_checked(i64::MAX as u64), Ok(i64::MAX));
        assert_eq!(qpdf_usize_to_offset_checked(42), Ok(42));
        assert_eq!(
            qpdf_u64_to_offset_checked(u64::MAX).unwrap_err(),
            "integer out of range converting 18446744073709551615 from a 8-byte unsigned type to a 8-byte signed type"
        );
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn qpdf_usize_to_offset_checked_reports_64_bit_unsigned_overflow() {
        assert_eq!(
            qpdf_usize_to_offset_checked(usize::MAX).unwrap_err(),
            "integer out of range converting 18446744073709551615 from a 8-byte unsigned type to a 8-byte signed type"
        );
    }

    #[test]
    fn qpdf_string_to_int_checked_handles_empty_and_negative_values() {
        assert_eq!(qpdf_string_to_int_checked("-"), QpdfIntParse::NoDigits);
        assert_eq!(qpdf_string_to_int_checked("-42"), QpdfIntParse::Value(-42));
    }

    #[test]
    fn qpdf_string_to_int_checked_matches_strtoll_prefix_rules() {
        assert_eq!(
            qpdf_string_to_int_checked("  +42trailing"),
            QpdfIntParse::Value(42)
        );
        assert_eq!(qpdf_string_to_int_checked("+-42"), QpdfIntParse::NoDigits);
    }

    #[test]
    fn qpdf_string_to_int_checked_overflows_at_i64_stage() {
        assert_eq!(
            qpdf_string_to_int_checked("9999999999999999999999999999999999999999"),
            QpdfIntParse::Overflow(
                "overflow/underflow converting 9999999999999999999999999999999999999999 to 64-bit integer".into()
            )
        );
    }

    #[test]
    fn qpdf_string_to_int_checked_overflows_at_i32_narrowing_stage() {
        assert_eq!(
            qpdf_string_to_int_checked("4294967296"),
            QpdfIntParse::Overflow(
                "integer out of range converting 4294967296 from a 8-byte signed type to a 4-byte signed type".into()
            )
        );
    }

    #[test]
    fn parse_numrange_matches_qpdf_groups_exclusions_and_position_filters() {
        assert_eq!(parse_numrange(b"1-5,x3", 5).unwrap(), vec![1, 2, 4, 5]);
        assert_eq!(parse_numrange(b"5-1", 5).unwrap(), vec![5, 4, 3, 2, 1]);
        assert_eq!(parse_numrange(b"1-5:odd", 5).unwrap(), vec![1, 3, 5]);
        assert_eq!(parse_numrange(b"1-5:even", 5).unwrap(), vec![2, 4]);
        assert_eq!(parse_numrange(b":odd", 5).unwrap(), Vec::<i32>::new());
        assert_eq!(parse_numrange(b":even", 5).unwrap(), Vec::<i32>::new());
        assert_eq!(parse_numrange(b"1,1-3:odd", 5).unwrap(), vec![1, 2]);
        assert_eq!(parse_numrange(b"1,1-3:even", 5).unwrap(), vec![1, 3]);
        assert_eq!(parse_numrange(b"01-03", 5).unwrap(), vec![1, 2, 3]);
        assert_eq!(parse_numrange(b"1-3,x2,4", 5).unwrap(), vec![1, 3, 4]);
    }

    #[test]
    fn parse_numrange_max_zero_and_nonpositive_values_follow_qpdf() {
        assert_eq!(parse_numrange(b"", 0).unwrap(), Vec::<i32>::new());
        assert_eq!(parse_numrange(b"0,r0,z", 0).unwrap(), vec![0, 1, 0]);
        assert_eq!(parse_numrange(b"z,r1", -1).unwrap(), vec![-1, -1]);
    }

    #[test]
    fn parse_numrange_truncates_at_nul_and_preserves_raw_error_bytes() {
        assert_eq!(parse_numrange(b"1-2\0not-a-range", 2).unwrap(), vec![1, 2]);
        let error = parse_numrange(b"1-\xff", 2).unwrap_err();
        assert_eq!(
            error.raw_message(),
            Some(b"error at * in numeric range *1-\xff: invalid range syntax".as_slice())
        );
    }

    #[test]
    fn parse_numrange_reports_qpdf_integer_overflow() {
        let error = parse_numrange(b"999999999999999999999999", 0).unwrap_err();
        assert_eq!(
            error.to_string(),
            "error at * in numeric range *999999999999999999999999: overflow/underflow converting 999999999999999999999999 to 64-bit integer"
        );
    }

    #[test]
    fn parse_numrange_reports_qpdf_trailing_comma_position() {
        let error = parse_numrange(b"1-5,:odd", 5).unwrap_err();
        assert_eq!(
            error.to_string(),
            "error at * in numeric range 1-5,*:odd: trailing comma"
        );
    }

    #[test]
    fn qpdf_size_to_int_matches_qintc_unsigned_narrowing() {
        assert_eq!(qpdf_size_to_int(17).unwrap(), 17);
        let error = qpdf_size_to_int(i32::MAX as usize + 1).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!(
                "integer out of range converting 2147483648 from a {}-byte unsigned type to a {}-byte signed type",
                std::mem::size_of::<usize>(),
                std::mem::size_of::<i32>()
            )
        );
    }

    #[test]
    fn parse_numrange_validates_group_syntax_before_exclusion_or_narrowing() {
        for input in [b"x".as_slice(), b"xfoo", b"x1-", b"2147483648x", b"0x"] {
            let error = parse_numrange(input, 5).unwrap_err();
            assert!(
                error.to_string().ends_with(": invalid range syntax"),
                "{input:?}: {error}"
            );
        }
    }

    #[test]
    fn parse_numrange_reports_invalid_suffix_and_first_exclusion() {
        let suffix = parse_numrange(b"1:unexpected", 5).unwrap_err();
        assert!(suffix.to_string().ends_with(": expected :even or :odd"));
        let exclusion = parse_numrange(b"x3", 5).unwrap_err();
        assert!(exclusion
            .to_string()
            .ends_with(": first range group may not be an exclusion"));
    }

    #[test]
    fn parse_numrange_matches_qpdf_narrowing_and_wrapping_boundaries() {
        let leading_zero = parse_numrange(b"02147483648", 0).unwrap_err();
        assert!(leading_zero
            .to_string()
            .contains("integer out of range converting 2147483648 from"));
        let leading_zero_short = parse_numrange(b"0004294967296", 0).unwrap_err();
        assert!(leading_zero_short
            .to_string()
            .contains("integer out of range converting 4294967296 from"));
        let wrapped = parse_numrange(b"r0", i32::MAX).unwrap_err();
        assert_eq!(
            wrapped.to_string(),
            "error at * in numeric range *r0: number -2147483648 out of range"
        );
    }

    #[test]
    fn same_file_identifies_hard_link_and_symlink_aliases() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original");
        let hard_link = dir.path().join("hard-link");
        let symlink = dir.path().join("symlink");
        let unrelated = dir.path().join("unrelated");
        std::fs::write(&original, b"content").unwrap();
        std::fs::write(&unrelated, b"content").unwrap();
        std::fs::hard_link(&original, &hard_link).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&original, &symlink).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(&original, &symlink).unwrap();

        assert!(same_file(&original, &original));
        assert!(same_file(&original, &hard_link));
        assert!(same_file(&original, &symlink));
        assert!(!same_file(&original, &unrelated));
    }

    #[test]
    fn same_file_returns_false_for_a_missing_path() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("existing");
        let missing = dir.path().join("missing");
        std::fs::write(&existing, b"content").unwrap();

        assert!(!same_file(&existing, &missing));
        assert!(!same_file(&missing, &missing));
    }

    #[cfg(unix)]
    #[test]
    fn same_file_does_not_open_a_fifo_and_completes_without_a_reader() {
        // qpdf's own `QUtil::same_file` compares `stat()` device/inode
        // numbers without opening either path (`libqpdf/QUtil.cc:601-604`).
        // A same_file implementation that opens its arguments (e.g. the
        // `same_file` crate's path-based `is_same_file`) would block
        // indefinitely here: opening a FIFO for reading waits for a writer,
        // and nothing in this test ever opens the write end. Bound the call
        // in a thread so a regression fails this test instead of hanging
        // the process.
        let dir = tempfile::tempdir().unwrap();
        let fifo_path = dir.path().join("fifo");
        let status = std::process::Command::new("mkfifo")
            .arg(&fifo_path)
            .status()
            .expect("mkfifo command should be available on Unix test runners");
        assert!(status.success(), "mkfifo failed: {status}");

        let (sender, receiver) = std::sync::mpsc::channel();
        let probe_path = fifo_path.clone();
        std::thread::spawn(move || {
            let _ = sender.send(same_file(&probe_path, &probe_path));
        });
        let result = receiver
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("same_file must not open a FIFO path; it deadlocks with no writer connected");
        assert!(result, "a FIFO path must compare equal to itself");
    }

    #[test]
    fn utf8_to_ascii_preserves_ascii_and_replaces_unrepresentable_text() {
        assert_eq!(utf8_to_ascii(b"A\xc3\xa9\xe2\x98\x83"), b"A??".to_vec());
    }

    #[test]
    fn utf8_to_ascii_replaces_invalid_sequences_one_byte_at_a_time() {
        assert_eq!(utf8_to_ascii(b"A\xc3(\xff"), b"A?(?".to_vec());
    }

    #[test]
    fn utf8_to_win_ansi_maps_extended_codepoints_and_nbsp() {
        assert_eq!(
            utf8_to_win_ansi("€—é\u{a0}☃".as_bytes()),
            vec![0x80, 0x97, 0xe9, 0xa0, b'?']
        );
    }

    #[test]
    fn utf8_to_mac_roman_maps_qpdf_extended_table() {
        assert_eq!(
            utf8_to_mac_roman("Äé†μ☃".as_bytes()),
            vec![0x80, 0x8e, 0xa0, 0xb5, b'?']
        );
    }

    #[test]
    fn empty_input_stays_empty_in_every_qpdf_single_byte_encoding() {
        assert!(utf8_to_ascii(b"").is_empty());
        assert!(utf8_to_win_ansi(b"").is_empty());
        assert!(utf8_to_mac_roman(b"").is_empty());
    }

    #[test]
    fn undefined_extended_slots_use_qpdfs_replacement_byte() {
        assert_eq!(utf8_to_win_ansi("\u{81}\u{8d}\u{9d}".as_bytes()), b"???");
        assert_eq!(
            utf8_to_mac_roman("\u{ad}\u{b0}\u{bd}".as_bytes()),
            vec![b'?', 0xa1, b'?']
        );
    }

    #[test]
    fn qpdf_utf8_decoder_covers_four_five_and_six_byte_forms() {
        let input = [
            0xf0, 0x9f, 0x98, 0x80, // U+1F600
            0xf8, 0x88, 0x80, 0x80, 0x80, // qpdf's five-byte form
            0xfc, 0x84, 0x80, 0x80, 0x80, 0x80, // qpdf's six-byte form
        ];
        assert_eq!(utf8_to_ascii(&input), b"???");
    }

    #[test]
    fn utf8_to_win_ansi_covers_qpdfs_extended_mapping() {
        let codepoints = [
            0x00a0, 0x0192, 0x0152, 0x0153, 0x0160, 0x0161, 0x0178, 0x017d, 0x017e, 0x02c6, 0x0303,
            0x2013, 0x2014, 0x2018, 0x2019, 0x201a, 0x201c, 0x201d, 0x201e, 0x2020, 0x2021, 0x2022,
            0x2026, 0x2030, 0x2039, 0x203a, 0x20ac, 0x2122,
        ];
        let input: String = codepoints
            .into_iter()
            .map(|codepoint| char::from_u32(codepoint).unwrap())
            .collect();
        assert_eq!(
            utf8_to_win_ansi(input.as_bytes()),
            vec![
                0xa0, 0x83, 0x8c, 0x9c, 0x8a, 0x9a, 0x9f, 0x8e, 0x9e, 0x88, 0x98, 0x96, 0x97, 0x91,
                0x92, 0x82, 0x93, 0x94, 0x84, 0x86, 0x87, 0x95, 0x85, 0x89, 0x8b, 0x9b, 0x80, 0x99,
            ]
        );
    }

    #[test]
    fn utf8_to_pdf_doc_preserves_ascii_and_the_direct_high_range() {
        assert_eq!(utf8_to_pdf_doc("Aé".as_bytes()), vec![b'A', 0xe9]);
    }

    #[test]
    fn checked_transcoders_separate_substitution_from_a_literal_question_mark() {
        // The whole point of qpdf's second overload: the bytes alone cannot
        // tell these apart, only the flag can (`libqpdf/QUtil.cc:1669-1673`).
        assert_eq!(utf8_to_pdf_doc_checked(b"\x1f"), (b"?".to_vec(), false));
        assert_eq!(utf8_to_pdf_doc_checked(b"?"), (b"?".to_vec(), true));
        // U+00AD is the other PDFDoc-specific omission (`:1586-1589`).
        assert_eq!(
            utf8_to_pdf_doc_checked("\u{ad}".as_bytes()),
            (b"?".to_vec(), false)
        );
        assert_eq!(utf8_to_pdf_doc_checked("€".as_bytes()), (vec![0xa0], true));

        // ASCII keeps 0x1f, so the same input is representable there
        // (`:1651-1655`); a high code point is not.
        assert_eq!(utf8_to_ascii_checked(b"\x1f"), (b"\x1f".to_vec(), true));
        assert_eq!(
            utf8_to_ascii_checked("é".as_bytes()),
            (b"?".to_vec(), false)
        );
    }

    #[test]
    fn utf8_to_pdf_doc_maps_the_euro_sign_to_its_pdfdoc_byte() {
        // PDFDocEncoding assigns U+20AC to 0xA0, which is outside the
        // 0xA1-0xFF direct range, so it has to come from the table:
        // qpdf's `unicode_to_pdf_doc` carries `{0x20ac, 0xa0}`
        // (`libqpdf/QUtil.cc:289`). The WinAnsi table maps the same
        // codepoint to 0x80 (`:255`), which is a different encoding.
        assert_eq!(utf8_to_pdf_doc("€".as_bytes()), vec![0xa0]);
    }

    #[test]
    fn utf8_to_pdf_doc_rejects_ascii_control_codes_pdfdoc_reassigns() {
        // qpdf test_driver.cc's own test_86: `utf8_to_pdf_doc` on a bare
        // U+001F fails and yields the replacement character alone, unlike
        // `utf8_to_ascii`, which passes every ASCII byte through unchanged.
        assert_eq!(utf8_to_pdf_doc(b"\x1f"), b"?");
        assert_eq!(utf8_to_ascii(b"\x1f"), b"\x1f");
        for byte in 0x18u8..=0x1f {
            assert_eq!(utf8_to_pdf_doc(&[byte]), b"?", "byte {byte:#x}");
        }
        assert_eq!(utf8_to_pdf_doc(b"\x7f"), b"?");
    }

    #[test]
    fn utf8_to_pdf_doc_rejects_soft_hyphen() {
        assert_eq!(utf8_to_pdf_doc("\u{ad}".as_bytes()), b"?");
    }

    #[test]
    fn utf8_to_pdf_doc_covers_qpdfs_extended_mapping() {
        let codepoints = [
            0x02d8, 0x02c7, 0x02c6, 0x02d9, 0x02dd, 0x02db, 0x02da, 0x02dc, 0x2022, 0x2020, 0x2021,
            0x2026, 0x2014, 0x2013, 0x0192, 0x2044, 0x2039, 0x203a, 0x2212, 0x2030, 0x201e, 0x201c,
            0x201d, 0x2018, 0x2019, 0x201a, 0x2122, 0xfb01, 0xfb02, 0x0141, 0x0152, 0x0160, 0x0178,
            0x017d, 0x0131, 0x0142, 0x0153, 0x0161, 0x017e, 0xfffd,
        ];
        let input: String = codepoints
            .into_iter()
            .map(|codepoint| char::from_u32(codepoint).unwrap())
            .collect();
        let expected: Vec<u8> = (0x18u8..=0x1f).chain(0x80u8..=0x9f).collect();
        assert_eq!(utf8_to_pdf_doc(input.as_bytes()), expected);
    }

    #[test]
    fn utf8_to_pdf_doc_flags_input_that_would_collide_with_a_bom() {
        // qpdf avoids emitting PDFDocEncoding bytes that a reader would
        // mistake for a UTF-16BE/LE or UTF-8 byte-order mark by checking the
        // *input* Unicode codepoints, not the output bytes: the check does
        // not consume input, so the flagged codepoints are still transcoded
        // (here, through the direct 0xA1-0xFF range) after the leading `?`.
        assert_eq!(
            utf8_to_pdf_doc("\u{fe}\u{ff}".as_bytes()),
            vec![b'?', 0xfe, 0xff]
        );
        assert_eq!(
            utf8_to_pdf_doc("\u{ff}\u{fe}".as_bytes()),
            vec![b'?', 0xff, 0xfe]
        );
        assert_eq!(
            utf8_to_pdf_doc("\u{ef}\u{bb}\u{bf}".as_bytes()),
            vec![b'?', 0xef, 0xbb, 0xbf]
        );
        // A prefix that only partially matches (or an unrelated string) does
        // not trigger the leading `?`.
        assert_eq!(utf8_to_pdf_doc("\u{fe}".as_bytes()), vec![0xfe]);
        assert_eq!(utf8_to_pdf_doc("A".as_bytes()), vec![b'A']);
    }

    #[test]
    fn empty_input_stays_empty_for_pdf_doc_too() {
        assert!(utf8_to_pdf_doc(b"").is_empty());
    }
}
