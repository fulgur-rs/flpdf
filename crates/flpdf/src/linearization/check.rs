//! Linearization detector and structural checker.
//!
//! qpdf correspondence: QPDF_linearization.cc `isLinearized` detection and structural validation represented as a standalone checker.
//!
//! This module validates that a PDF file conforms to the linearization layout
//! described in ISO 32000-1 Annex F.  It is invoked by the `check-linearization`
//! CLI subcommand but lives in the library so that future tests and tools can
//! reuse it without going through the CLI layer.
//!
//! # Checked invariants
//!
//! | Field | Invariant checked |
//! |-------|-------------------|
//! | `/Linearized` | The first object in the file (physical position, not object number) has the key with a positive numeric value |
//! | `/L`  | Value equals the actual file length (in bytes) |
//! | `/N`  | Value equals the number of pages in the document |
//! | `/O`  | Refers to an existing object whose dict contains `/Type /Page` |
//! | `/H`  | Primary/overflow streams decode and Page/Shared/Outline tables match qpdf's computed layout |
//! | `/E`  | Value is less than the file length and matches qpdf's part-6 extent envelope |
//! | `/T`  | Whitespace from the byte offset reaches qpdf's first xref item |
//!
//! # Exit semantics (used by CLI)
//!
//! The function returns a `LinearizationCheckResult`:
//! - `Ok(())` — all checks passed
//! - `Err(LinearizationCheckError::NotLinearized)` — the first object in the
//!   file (physical position, not object number) has no `/Linearized` key
//! - `Err(LinearizationCheckError::InvalidParam { … })` — a param-dict invariant failed
//! - `Err(LinearizationCheckError::Exc(…))` — qpdf raised a structured
//!   damaged-PDF exception while checking the hint data
//! - `Err(LinearizationCheckError::Io(…))` — I/O failure reading the file

use super::lin_data::{self, LinDataError, LinHintData, LinParts};
use super::show::{
    read_h_generic, read_h_page_offset, read_h_shared_object, read_hint_offsets, HGeneric,
    HPageOffset, HSharedObject, HintTableError, ShowLinearizationError,
};
use crate::qpdf_obj_gen::ObjGen;
use crate::{DecodeLevel, ObjectHandle, ObjectRef, PageDocumentHelper, Pdf, Result, XrefEntry};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{BufReader, Read, Seek};
use std::rc::Rc;

// ---------------------------------------------------------------------------
// Error type
// ---------------------------------------------------------------------------

/// Reason a linearization check failed.
#[derive(Debug)]
pub enum LinearizationCheckError {
    /// The PDF is not linearized: the first object physically present in the
    /// file is missing or does not
    /// expose a `/Linearized` key. PDF 1.7 Annex F.2.2.1 mandates that the
    /// linearization parameter dictionary be the first object in a linearized
    /// file, regardless of its object number.
    NotLinearized,
    /// A param-dict invariant failed.  `message` describes what went wrong in
    /// actionable terms suitable for printing to stderr.
    InvalidParam { message: String },
    /// A qpdf-shaped damaged-PDF exception whose complete location context
    /// must survive the caller's warning conversion.
    Exc(crate::Exc),
    /// An I/O or parse error occurred while reading the file.
    Io(Box<dyn std::error::Error + Send + Sync>),
}

impl fmt::Display for LinearizationCheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LinearizationCheckError::NotLinearized => {
                write!(
                    f,
                    "not a linearized PDF: the first object in the file has no /Linearized key"
                )
            }
            LinearizationCheckError::InvalidParam { message } => {
                write!(f, "linearization check failed: {message}")
            }
            LinearizationCheckError::Exc(error) => error.fmt(f),
            LinearizationCheckError::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

impl std::error::Error for LinearizationCheckError {}

impl From<crate::Error> for LinearizationCheckError {
    fn from(e: crate::Error) -> Self {
        match e {
            crate::Error::Exc(error) => LinearizationCheckError::Exc(error),
            other => LinearizationCheckError::Io(Box::new(other)),
        }
    }
}

impl From<std::io::Error> for LinearizationCheckError {
    fn from(e: std::io::Error) -> Self {
        LinearizationCheckError::Io(Box::new(e))
    }
}

/// Shorthand result type for the checker.
pub type CheckResult = std::result::Result<(), LinearizationCheckError>;

impl<R: Read + Seek> Pdf<R> {
    /// Return whether qpdf would classify this document as linearized.
    ///
    /// This ports `QPDF::isLinearized` from
    /// `libqpdf/QPDF_linearization.cc:84-155`: only the first 1024-byte
    /// candidate scan, `/Linearized`, and integer `/L` participate. Structural
    /// candidate resolution failures become `false`, as qpdf's
    /// `QPDF::resolve` converts damaged objects to null
    /// (`libqpdf/QPDF.cc:1700-1753`); logger and source-operation failures are
    /// returned to the caller.
    ///
    /// The predicate lives with the `QPDF_linearization.cc` responsibility;
    /// the source seek/read seam remains owned by the canonical resolver.
    /// The deeper `/N`, `/O`, `/H`, `/T`, and `/P` checks belong to this
    /// module's [`check_linearization`] analogue.
    pub fn is_linearized(&mut self) -> Result<bool> {
        let Some(object_ref) = self.linearization_candidate_ref()? else {
            return Ok(false);
        };

        let candidate = self.get_object_handle(object_ref);
        let Some(dictionary) = candidate.try_as_dictionary()? else {
            return Ok(false);
        };

        let Some(linearized) = dictionary.get(&b"/Linearized"[..]) else {
            return Ok(false);
        };
        linearized.try_dereference()?;
        let value = if let Some(value) = linearized.try_as_integer()? {
            value as f64
        } else if let Some(value) = linearized.as_real() {
            value
        } else {
            return Ok(false);
        };
        if !value.is_finite() || value.floor() != 1.0 {
            return Ok(false);
        }

        if let Some(l_value) = dictionary.get(&b"/L"[..]) {
            l_value.try_dereference()?;
            if let Some(l_value) = l_value.try_as_integer()? {
                let file_size = self.resolver.source_length()?;
                if l_value < 0 || l_value as u64 != file_size {
                    return Ok(false);
                }
            }
        }

        Ok(true)
    }
}

/// Outcome of qpdf's linearization-parameter loading phase for the generic
/// document check.
///
/// `QPDF::readLinearizationData` (`QPDF_linearization.cc:161-230`) runs before
/// `checkLinearizationInternal` and reports malformed parameter dictionaries as
/// warnings. A first-page-object mismatch is a later soft warning
/// (`QPDF_linearization.cc:419-433`), not a malformed-dictionary error. Keep
/// this small preflight separate from [`check_linearization`], whose stricter
/// structural checks are also used by `check-linearization`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinearizationParameterCheck {
    Clean,
    Warning(&'static str),
    Error {
        object: &'static str,
        message: &'static str,
    },
}

/// Replay the `/N`, `/O`, and `/P` responsibility boundary used by qpdf's
/// generic document check.
///
/// The required-key type gate follows qpdf's all-keys check, so a malformed
/// `/P` reports the same dictionary-level diagnostic as malformed `/H`, `/O`,
/// `/E`, `/N`, or `/T`. `/N` is checked against the page tree while loading
/// linearization data; `/O` is compared to the first page only after that load
/// succeeds. Hint-stream internals remain owned by [`check_linearization`]'s
/// separate strict route.
pub(crate) fn check_linearization_parameters<R: Read + Seek>(
    pdf: &mut Pdf<R>,
) -> Result<LinearizationParameterCheck> {
    let Some(object_ref) = pdf.linearization_candidate_ref()? else {
        return Ok(LinearizationParameterCheck::Clean); // cov:ignore: the caller already accepted the same linearization candidate
    };
    let candidate = pdf.get_object_handle(object_ref);
    if !candidate.try_is_dictionary()? {
        return Ok(LinearizationParameterCheck::Clean);
    }

    let h = candidate.try_get_key(b"/H")?;
    let o = candidate.try_get_key(b"/O")?;
    let e = candidate.try_get_key(b"/E")?;
    let n = candidate.try_get_key(b"/N")?;
    let t = candidate.try_get_key(b"/T")?;
    let p = candidate.try_get_key(b"/P")?;

    let h_is_array = resolved_is_array(&h)?;
    let o_is_integer = resolved_is_integer(&o)?;
    let e_is_integer = resolved_is_integer(&e)?;
    let n_is_integer = resolved_is_integer(&n)?;
    let t_is_integer = resolved_is_integer(&t)?;
    let p_is_valid = {
        p.try_dereference()?;
        p.try_is_null()? || p.try_as_integer()?.is_some()
    };
    if !(h_is_array && o_is_integer && e_is_integer && n_is_integer && t_is_integer && p_is_valid) {
        return Ok(LinearizationParameterCheck::Error {
            object: "linearization dictionary",
            message: "some keys in linearization dictionary are of the wrong type",
        });
    }

    let pages = PageDocumentHelper::new(pdf).get_all_pages()?;
    let page_count = pages.len() as i64;
    if n.try_as_integer()? != Some(page_count) {
        return Ok(LinearizationParameterCheck::Error {
            object: "linearization hint table",
            message: "/N does not match number of pages",
        });
    }

    let Some(first_page) = pages.first() else {
        return Ok(LinearizationParameterCheck::Clean);
    };
    if o.try_as_integer()? != Some(i64::from(first_page.get_obj_gen().get_obj())) {
        return Ok(LinearizationParameterCheck::Warning(
            "first page object (/O) mismatch",
        ));
    }

    Ok(LinearizationParameterCheck::Clean)
}

fn resolved_is_array(handle: &ObjectHandle) -> Result<bool> {
    handle.try_is_array()
}

fn resolved_is_integer(handle: &ObjectHandle) -> Result<bool> {
    Ok(handle.try_as_integer()?.is_some())
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Return an `InvalidParam` error with a formatted message.
macro_rules! fail {
    ($($arg:tt)*) => {
        return Err(LinearizationCheckError::InvalidParam {
            message: format!($($arg)*),
        })
    };
}

/// Extract a qpdf-style non-negative integer from a canonical object handle.
///
/// `readLinearizationData` checks `isInteger()` before reading `/O`, `/E`,
/// `/N`, `/T`, `/P`, and every `/H` item.  Do not accept an integer-valued
/// real here: that would make malformed linearization dictionaries pass the
/// consumer route even though qpdf rejects them.
fn as_u64(obj: &ObjectHandle, key: &str) -> std::result::Result<u64, LinearizationCheckError> {
    match obj
        .try_as_integer()
        .map_err(LinearizationCheckError::from)?
    {
        Some(n) if n >= 0 => Ok(n as u64),
        _ => {
            let type_name = obj.type_name().map_err(LinearizationCheckError::from)?;
            Err(LinearizationCheckError::InvalidParam {
                message: format!("/{key} is not a non-negative integer (got {type_name})"),
            })
        }
    }
}

fn map_show_error(error: ShowLinearizationError) -> LinearizationCheckError {
    match error {
        ShowLinearizationError::Malformed { message } => {
            LinearizationCheckError::InvalidParam { message }
        }
        ShowLinearizationError::Io(error) => LinearizationCheckError::Io(error),
    }
}

/// Map a hint table decode failure the way qpdf's `checkLinearization`
/// reports it: a `BitStream` runtime error keeps its bare message, and the
/// object-count bounds are `damagedPDF("linearization hint table", ...)` at
/// the source's last offset.
fn map_hint_table_error<R: Read + Seek>(
    pdf: &Pdf<R>,
    error: HintTableError,
) -> LinearizationCheckError {
    match error {
        HintTableError::Show(error) => map_show_error(error),
        HintTableError::Damaged(detail) => {
            let offset = pdf.source_last_offset();
            LinearizationCheckError::Exc(crate::Exc::new(
                crate::ErrorCode::DamagedPdf,
                pdf.input_description(),
                b"linearization hint table",
                i64::try_from(offset).unwrap_or(i64::MAX),
                detail.as_bytes(),
            ))
        }
    }
}

/// Return `true` if `b` is a PDF whitespace byte (ISO 32000-1 §7.2.3).
fn is_pdf_whitespace(b: u8) -> bool {
    matches!(b, b'\0' | b'\t' | b'\n' | b'\x0c' | b'\r' | b' ')
}

/// The computed data qpdf's hint-table checks compare against: the part 8
/// objects and the object-number side of `calculateLinearizationData`'s hint
/// data (`QPDF_linearization.cc:1383-1730`).
struct ComputedHintData {
    page_object_counts: Vec<u32>,
    page_shared_objects: Vec<Vec<i32>>,
    part8_objects: Vec<ObjGen>,
    outline_first_object: i32,
    outline_nobjects: i32,
    outlines_max_end: i64,
}

impl ComputedHintData {
    fn new(parts: &LinParts, hint: LinHintData) -> Self {
        Self {
            page_object_counts: hint
                .page_nobjects
                .iter()
                .map(|&count| u32::try_from(count).unwrap_or(0))
                .collect(),
            page_shared_objects: hint.page_shared_objects,
            part8_objects: parts.part8.clone(),
            outline_first_object: hint.outline_first_object,
            outline_nobjects: hint.outline_nobjects,
            outlines_max_end: hint.outlines_max_end,
        }
    }
}

fn xref_object_stream_data<R: Read + Seek>(pdf: &mut Pdf<R>) -> BTreeMap<u32, u32> {
    let mut object_stream_data = BTreeMap::new();
    for (object_ref, entry) in pdf.get_xref_table() {
        if let XrefEntry::Compressed { stream, .. } = entry {
            object_stream_data.insert(object_ref.number, stream);
        }
    }
    object_stream_data
}

/// Run qpdf 12.4.3's `prepare(object_stream_data, false)` and
/// `calculateLinearizationData`, as `checkLinearizationInternal` does before
/// checking `/E` (`QPDF_linearization.cc:860-876`).
fn calculate_linearization_data<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    parts: &mut LinParts,
    warnings: Option<&mut Vec<String>>,
) -> std::result::Result<LinHintData, LinearizationCheckError> {
    let object_stream_data = xref_object_stream_data(pdf);
    let categories = lin_data::prepare(pdf, &object_stream_data, false)
        .map_err(LinearizationCheckError::from)?;
    if let Some(warnings) = warnings {
        warnings.extend(categories.warnings.iter().cloned());
    }
    match lin_data::calculate(pdf, &categories, &object_stream_data, parts) {
        Ok(hint) => Ok(hint),
        Err(LinDataError::Exc(error)) => Err(LinearizationCheckError::Exc(error)),
        // cov:ignore-start: calculate reads objects prepare already resolved and page numbers prepare assigned (see lin_data)
        Err(LinDataError::Core(error)) => Err(error.into()),
        Err(LinDataError::Internal(message)) => {
            Err(LinearizationCheckError::InvalidParam { message })
        } // cov:ignore-end
    }
}

#[cfg(test)]
fn compute_hint_data<R: Read + Seek>(pdf: &mut Pdf<R>) -> Result<ComputedHintData> {
    let mut parts = LinParts::default();
    let hint = calculate_linearization_data(pdf, &mut parts, None)
        .map_err(|error| crate::Error::Unsupported(error.to_string()))?; // cov:ignore: test helper; llvm maps the closure cleanup here
    Ok(ComputedHintData::new(&parts, hint))
}

fn hint_warning(
    collect_soft_warnings: bool,
    warnings: &mut Vec<String>,
    message: impl Into<String>,
) -> std::result::Result<(), LinearizationCheckError> {
    let message = message.into();
    if collect_soft_warnings {
        warnings.push(message);
        Ok(())
    } else {
        Err(LinearizationCheckError::InvalidParam { message })
    }
}

fn adjusted_hint_offset(offset: u64, h_offset: u64, h_length: u64) -> u64 {
    if offset >= h_offset {
        offset.wrapping_add(h_length)
    } else {
        offset
    }
}

/// Convert a bitstream value the way qpdf's `BitStream::getBitsInt` converts
/// its unsigned 32-bit result to `int` (`BitStream.cc:46-52`).
fn qpdf_hint_i32(value: u64) -> i32 {
    value as u32 as i32
}

/// qpdf stores `nobjects_minus_one` as a signed `int` and adds one using that
/// type (`QPDF_linearization.cc:773`). Use wrapping arithmetic to reproduce
/// the packaged qpdf build's two's-complement result for malformed high-bit
/// values without relying on Rust debug/release overflow behavior.
fn qpdf_shared_object_count(nobjects_minus_one: u64) -> i32 {
    qpdf_hint_i32(nobjects_minus_one).wrapping_add(1)
}

/// Port of `Lin::getLinearizationOffset` (`QPDF_linearization.cc:921-937`):
/// a compressed object's offset is that of its object stream, which must
/// itself be an uncompressed object.
fn linearization_offset<R: Read + Seek>(
    pdf: &Pdf<R>,
    xref: &BTreeMap<ObjGen, XrefEntry>,
    object_gen: ObjGen,
) -> std::result::Result<u64, LinearizationCheckError> {
    linearization_offset_inner(pdf, xref, object_gen, false)
}

fn linearization_offset_inner<R: Read + Seek>(
    pdf: &Pdf<R>,
    xref: &BTreeMap<ObjGen, XrefEntry>,
    object_gen: ObjGen,
    require_type_1: bool,
) -> std::result::Result<u64, LinearizationCheckError> {
    let stop = |message: &str| {
        LinearizationCheckError::Exc(crate::Exc::new(
            crate::ErrorCode::DamagedPdf,
            pdf.input_description(),
            b"",
            i64::try_from(pdf.source_last_offset()).unwrap_or(i64::MAX),
            message,
        ))
    };
    match xref.get(&object_gen).copied() {
        Some(XrefEntry::Uncompressed { offset }) => Ok(offset),
        Some(XrefEntry::Compressed { stream, .. }) => {
            if require_type_1 {
                return Err(stop(
                    "the object stream containing an object is itself contained in an object stream",
                ));
            }
            let stream_gen = ObjGen::new(i32::try_from(stream).unwrap_or(i32::MAX), 0);
            linearization_offset_inner(pdf, xref, stream_gen, true)
        }
        Some(XrefEntry::Free { .. }) | None => Err(stop(
            "getLinearizationOffset called for xref entry not of type 1 or 2",
        )),
    }
}

fn length_next_n<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    xref: &BTreeMap<ObjGen, XrefEntry>,
    first_object: i32,
    nobjects: u64,
    file_len: u64,
    collect_soft_warnings: bool,
    warnings: &mut Vec<String>,
) -> std::result::Result<i128, LinearizationCheckError> {
    // A valid object sequence cannot contain more entries than the input file
    // can contain bytes, nor drastically more entries than the document
    // actually has objects. Combine both bounds: `file_len` alone is too
    // permissive for a large file with a sparse xref (a small malformed PDF
    // padded with junk bytes could still claim a hint count near the total
    // file size), and the xref-derived bound alone is too permissive for a
    // tiny file (a few-KB PDF could still claim up to xref.len() + 1_000_000
    // objects). Taking the smaller of the two keeps a corrupt 32-bit hint
    // count from turning the checker into an unbounded loop while preserving
    // every valid PDF (each indirect object consumes at least one byte, and a
    // valid hint table never claims more objects than the document has).
    // qpdf 11.9.0's lengthNextN has no corresponding bound
    // (libqpdf/QPDF_linearization.cc:589-604); this is defense-in-depth for
    // malformed input and does not change valid linearization output.
    let bound = file_len.min(xref.len() as u64 + 1_000_000);
    if nobjects > bound {
        return Err(LinearizationCheckError::InvalidParam {
            message: format!("hint table object count {nobjects} exceeds bound {bound}"),
        });
    }

    let mut length = 0_i128;
    for index in 0..nobjects {
        let index = i32::try_from(index).map_err(|_| {
            // cov:ignore-start: qpdf's lengthNextN uses signed int object numbers
            LinearizationCheckError::InvalidParam {
                message: format!("object sequence starting at {first_object} overflows qpdf int"),
            }
            // cov:ignore-end
        })?; // cov:ignore: LLVM maps this successful conversion continuation to the closure's unhit error region
        let object_number = first_object.checked_add(index).ok_or_else(|| {
            LinearizationCheckError::InvalidParam {
                message: format!("object sequence starting at {first_object} overflows qpdf int"),
            }
        })?;
        let object_gen = ObjGen::new(object_number, 0);
        if !xref.contains_key(&object_gen) {
            hint_warning(
                collect_soft_warnings,
                warnings,
                format!("no xref table entry for {object_number} 0"),
            )?; // cov:ignore: llvm maps the warning closure cleanup to this continue
            continue;
        }
        let offset = linearization_offset(pdf, xref, object_gen)?;
        let object = pdf.get_object_handle_by_raw_identity(object_number, 0);
        object
            .try_dereference()
            .map_err(LinearizationCheckError::from)?;
        let (_, end_after_space) = object.end_offsets();
        // qpdf still computes the length from its cached -1 end position for
        // a programmatically replaced object, then reports the mismatch as a
        // soft linearization warning (`QPDF_linearization.cc:652-661`).
        length += i128::from(end_after_space) - i128::from(offset);
    }
    Ok(length)
}

struct HintTableCheckInput<'a> {
    page_hints: &'a HPageOffset,
    shared_hints: &'a HSharedObject,
    outline_hints: Option<&'a HGeneric>,
    h_offset: u64,
    h_length: u64,
    file_len: u64,
    collect_soft_warnings: bool,
    warnings: &'a mut Vec<String>,
}

fn check_hint_tables<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    pages: &[ObjGen],
    computed: ComputedHintData,
    input: HintTableCheckInput<'_>,
) -> std::result::Result<(), LinearizationCheckError> {
    let HintTableCheckInput {
        page_hints,
        shared_hints,
        outline_hints,
        h_offset,
        h_length,
        file_len,
        collect_soft_warnings,
        warnings,
    } = input;
    let xref = pdf.get_raw_xref_table();

    if page_hints.entries.len() != pages.len() {
        return Err(LinearizationCheckError::InvalidParam {
            message: format!(
                "page offset hint table has {} entries but the document has {} pages",
                page_hints.entries.len(),
                pages.len()
            ),
        });
    }

    let mut shared_idx_to_obj = BTreeMap::new();
    // `compute_hint_data` above rejects an empty page list before this point.
    let first_page = pages[0];

    if shared_hints.nshared_total < shared_hints.nshared_first_page {
        hint_warning(
            collect_soft_warnings,
            warnings,
            "shared object hint table: ntotal < nfirst_page",
        )?; // cov:ignore: llvm maps the warning closure cleanup to the following page loop
    } else {
        let mut current_object = first_page.get_obj();
        for index in 0..shared_hints.nshared_total as usize {
            if index == shared_hints.nshared_first_page as usize {
                let first_shared_obj = qpdf_hint_i32(shared_hints.first_shared_obj);
                if let Some(first_part8) = computed.part8_objects.first() {
                    if first_shared_obj != first_part8.get_obj() {
                        hint_warning(
                            collect_soft_warnings,
                            warnings,
                            format!(
                                "first shared object number mismatch: hint table = {}; computed = {}",
                                first_shared_obj,
                                first_part8.get_obj()
                            ),
                        )?; // cov:ignore: llvm maps this warning closure cleanup to the enclosing transition
                    }
                } else {
                    hint_warning(
                        collect_soft_warnings,
                        warnings,
                        "part 8 is empty but nshared_total > nshared_first_page",
                    )?; // cov:ignore: llvm maps this warning closure cleanup to the following object sequence
                }
                current_object = first_shared_obj;
                let object_gen = ObjGen::new(current_object, 0);
                if !xref.contains_key(&object_gen) {
                    return Err(LinearizationCheckError::Exc(crate::Exc::new(
                        crate::ErrorCode::DamagedPdf,
                        pdf.input_description(),
                        b"",
                        i64::try_from(pdf.source_last_offset()).unwrap_or(i64::MAX),
                        b"unknown object in shared object hint table",
                    )));
                }
                let computed_offset = linearization_offset(pdf, &xref, object_gen)?;
                let hint_offset =
                    adjusted_hint_offset(shared_hints.first_shared_offset, h_offset, h_length);
                if computed_offset != hint_offset {
                    hint_warning(
                        collect_soft_warnings,
                        warnings,
                        format!(
                            "first shared object offset mismatch: hint table = {hint_offset}; computed = {computed_offset}"
                        ),
                    )?;
                }
            }

            let entry = shared_hints.entries.get(index).ok_or_else(|| {
                LinearizationCheckError::InvalidParam {
                    message: format!("shared object hint table is missing entry {index}"),
                }
            })?;
            let nobjects = qpdf_shared_object_count(entry.nobjects_minus_one);
            // qpdf's `for (int i = 0; i < n; ++i)` contributes no object
            // extents when a malformed hint decodes to a non-positive count.
            let nobjects_for_length = u64::try_from(nobjects).unwrap_or(0);
            let computed_length = length_next_n(
                pdf,
                &xref,
                current_object,
                nobjects_for_length,
                file_len,
                collect_soft_warnings,
                warnings,
            )?; // cov:ignore: llvm maps this warning closure cleanup to the page-count branch
            let hint_length =
                i128::from(shared_hints.min_group_length) + i128::from(entry.delta_group_length);
            if computed_length != hint_length {
                hint_warning(
                    collect_soft_warnings,
                    warnings,
                    format!(
                        "shared object {index} length mismatch: hint table = {hint_length}; computed = {computed_length}"
                    ),
                )?;
            }
            shared_idx_to_obj.insert(index as u64, current_object);
            // cov:ignore-start: the sequence starts at an object with an xref row and each group is bounded by the file length, so it cannot reach i32::MAX
            current_object = current_object.checked_add(nobjects).ok_or_else(|| {
                LinearizationCheckError::InvalidParam {
                    message: format!("shared object {index} sequence overflows qpdf int"),
                }
            })?;
            // cov:ignore-end
        }
    }

    // qpdf checks this before entering the per-page loop, but only after
    // `checkHSharedObject` has populated the shared-index map
    // (`QPDF_linearization.cc:624-632`). Preserve that diagnostic order.
    let computed_first_page_offset = linearization_offset(pdf, &xref, first_page)?;
    let hint_first_page_offset =
        adjusted_hint_offset(page_hints.first_page_offset, h_offset, h_length);
    if hint_first_page_offset != computed_first_page_offset {
        hint_warning(
            collect_soft_warnings,
            warnings,
            "first page object offset mismatch",
        )?;
    }

    for (page_number, (entry, &computed_count)) in page_hints
        .entries
        .iter()
        .zip(&computed.page_object_counts)
        .enumerate()
    {
        let hint_count = page_hints
            .min_nobjects
            .checked_add(u32::try_from(entry.delta_nobjects).map_err(|_| {
                LinearizationCheckError::InvalidParam {
                    message: format!("page {page_number} object count does not fit in u32"),
                }
            })?)
            .ok_or_else(|| LinearizationCheckError::InvalidParam {
                message: format!("page {page_number} object count overflows"),
            })?;
        if hint_count != computed_count {
            hint_warning(
                collect_soft_warnings,
                warnings,
                format!(
                    "object count mismatch for page {page_number}: hint table = {hint_count}; computed = {computed_count}"
                ),
            )?; // cov:ignore: llvm maps this length-call cleanup to the page-length comparison
        }

        let first_object = pages[page_number].get_obj();
        let computed_length = length_next_n(
            pdf,
            &xref,
            first_object,
            hint_count as u64,
            file_len,
            collect_soft_warnings,
            warnings,
        )?; // cov:ignore: llvm maps this length-call cleanup to the following page-length comparison
        let hint_length =
            i128::from(page_hints.min_page_length) + i128::from(entry.delta_page_length);
        if computed_length != hint_length {
            let offset = linearization_offset(pdf, &xref, pages[page_number])?;
            hint_warning(
                collect_soft_warnings,
                warnings,
                format!(
                    "page length mismatch for page {page_number}: hint table = {hint_length}; computed length = {computed_length} (offset = {offset})"
                ),
            )?; // cov:ignore: llvm maps this warning closure cleanup to the page shared-set loop
        }

        if page_number == 0 && entry.nshared_objects > 0 {
            hint_warning(
                collect_soft_warnings,
                warnings,
                "page 0 has shared identifier entries",
            )?;
        }
        let mut hint_shared = BTreeSet::new();
        for identifier in &entry.shared_identifiers {
            let Some(object_number) = shared_idx_to_obj.get(identifier) else {
                // qpdf's `no_ci_stop_if(..., "", false)`: a damaged-PDF
                // exception without an offset.
                return Err(LinearizationCheckError::Exc(crate::Exc::new(
                    crate::ErrorCode::DamagedPdf,
                    pdf.input_description(),
                    b"",
                    0,
                    format!(
                        "unable to get object {identifier} for item in shared objects hint table"
                    ),
                )));
            };
            hint_shared.insert(*object_number);
        }
        let computed_shared: BTreeSet<i32> = computed.page_shared_objects[page_number]
            .iter()
            .copied()
            .collect();

        for object_number in hint_shared.difference(&computed_shared) {
            hint_warning(
                collect_soft_warnings,
                warnings,
                format!(
                    "page {page_number}: shared object {object_number}: in hint table but not computed list"
                ),
            )?; // cov:ignore: llvm maps this warning closure cleanup to the hint shared-set loop
        }
        for object_number in computed_shared.difference(&hint_shared) {
            hint_warning(
                collect_soft_warnings,
                warnings,
                format!(
                    "page {page_number}: shared object {object_number}: in computed list but not hint table"
                ),
            )?; // cov:ignore: llvm maps this warning closure cleanup to the computed shared-set loop
        }
    }

    // `checkHOutlines` (`QPDF_linearization.cc:1164-1210`).
    let outline_hint = outline_hints.cloned().unwrap_or(HGeneric {
        first_object: 0,
        first_object_offset: 0,
        nobjects: 0,
        group_length: 0,
    });
    if i64::from(computed.outline_nobjects) == i64::from(outline_hint.nobjects) {
        if computed.outline_nobjects == 0 {
            return Ok(());
        }
        if i64::from(computed.outline_first_object)
            == i64::try_from(outline_hint.first_object).unwrap_or(-1)
        {
            let outlines = pdf
                .root_handle()
                .and_then(|root| root.try_get_key(b"/Outlines"))
                .map_err(LinearizationCheckError::from)?;
            if !outlines.is_indirect() {
                hint_warning(
                    collect_soft_warnings,
                    warnings,
                    "/Outlines key of root dictionary is not indirect",
                )?;
                return Ok(());
            }
            let object_gen = outlines.get_obj_gen();
            if !xref.contains_key(&object_gen) {
                return Err(LinearizationCheckError::Exc(crate::Exc::new(
                    crate::ErrorCode::DamagedPdf,
                    pdf.input_description(),
                    b"",
                    i64::try_from(pdf.source_last_offset()).unwrap_or(i64::MAX),
                    b"unknown object in outlines hint table",
                )));
            }
            let computed_offset = linearization_offset(pdf, &xref, object_gen)?;
            let computed_length =
                i128::from(computed.outlines_max_end) - i128::from(computed_offset);
            let hint_offset =
                adjusted_hint_offset(outline_hint.first_object_offset, h_offset, h_length);
            if computed_offset != hint_offset {
                hint_warning(
                    collect_soft_warnings,
                    warnings,
                    format!(
                        "incorrect offset in outlines table: hint table = {hint_offset}; computed = {computed_offset}"
                    ),
                )?;
            }
            if computed_length != i128::from(outline_hint.group_length) {
                hint_warning(
                    collect_soft_warnings,
                    warnings,
                    format!(
                        "incorrect length in outlines table: hint table = {}; computed = {computed_length}",
                        outline_hint.group_length
                    ),
                )?;
            }
        } else {
            hint_warning(
                collect_soft_warnings,
                warnings,
                "incorrect first object number in outline hints table.",
            )?;
        }
    } else {
        hint_warning(
            collect_soft_warnings,
            warnings,
            "incorrect object count in outline hint table",
        )?;
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Run all linearization structural checks on `pdf`.
///
/// `file_bytes` is the raw content of the PDF file (used for byte-level checks
/// on `/T` and `/H`).  `file_len` must equal `file_bytes.len()`.
///
/// Returns `Ok(())` if all checks pass, or the first failing
/// [`LinearizationCheckError`] otherwise.
///
/// # Errors
///
/// Returns [`LinearizationCheckError::NotLinearized`] when no first object
/// header can be located, the first object is not a dictionary, or it has no
/// positive `/Linearized` key.
///
/// Returns [`LinearizationCheckError::InvalidParam`] when a param-dict
/// invariant fails: a value (`/L`, `/N`, `/O`, `/E`, `/T`, `/H` elements) is
/// not a non-negative integer, `/O` does not fit in `u32` or does not refer to
/// a Page object, `/L` does not equal the file length, `/N` does not equal the
/// page count, `/E` is not less than the file length, `/H` is malformed, the
/// hint stream cannot be located or decoded, or strict `/T` position
/// comparison reports a mismatch against the xref parser's first item.
///
/// Returns [`LinearizationCheckError::Exc`] when a damaged-PDF condition
/// has qpdf's structured filename, object description, and offset context,
/// such as an out-of-bounds hint-table offset.
///
/// Returns [`LinearizationCheckError::Io`] when resolving an object via `pdf`
/// or enumerating the page references fails.
///
/// # Side effects
///
/// Computing the part-6 (first page) source extent runs the same object
/// classification pass qpdf performs before checking
/// (`QPDF_linearization.cc:495`, `optimize(object_stream_data, false)`),
/// which mutates `pdf`: a direct `/Outlines` dictionary is made indirect and
/// the page tree's inherited attributes may be pushed down. A `pdf` checked
/// this way is not guaranteed to produce identical bytes to an unchecked
/// `pdf` on a subsequent write, matching qpdf's own behavior.
pub fn check_linearization<R: Read + Seek>(pdf: &mut Pdf<R>, file_bytes: &[u8]) -> CheckResult {
    check_linearization_inner(
        pdf,
        file_bytes,
        false,
        false,
        None,
        &mut LinParts::default(),
        &mut Vec::new(),
    )
}

/// Run the linearization checks while retaining qpdf's soft warning messages.
///
/// `skip_first_page_warning` is used after the parameter preflight has already
/// emitted qpdf's `/O` warning. The referenced object is still validated by
/// the shared checker; only the duplicate soft comparison is skipped.
pub(crate) fn check_linearization_warnings<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    file_bytes: &[u8],
    skip_first_page_warning: bool,
) -> CheckWarnings {
    let mut warnings = Vec::new();
    let result = check_linearization_inner(
        pdf,
        file_bytes,
        true,
        skip_first_page_warning,
        None,
        &mut LinParts::default(),
        &mut warnings,
    );
    CheckWarnings { warnings, result }
}

/// The soft warnings a check issued, in order, and the error that stopped it,
/// if any. qpdf reports each warning as it finds it, so the warnings issued
/// before a stop still reach the user.
pub(crate) struct CheckWarnings {
    pub(crate) warnings: Vec<String>,
    pub(crate) result: std::result::Result<(), LinearizationCheckError>,
}

#[cfg(test)]
impl CheckWarnings {
    /// The warnings when the check completed, or the error that stopped it.
    fn into_result(self) -> std::result::Result<Vec<String>, LinearizationCheckError> {
        self.result.map(|()| self.warnings)
    }
}

/// Run warning-producing checks while reusing hint data already loaded by
/// `show-linearization`. qpdf keeps this data in its linearization cache, so
/// the second check must not resolve the hint stream again.
pub(crate) fn check_linearization_warnings_with_hint_data<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    file_bytes: &[u8],
    skip_first_page_warning: bool,
    hint_dict: &ObjectHandle,
    hint_bytes: &[u8],
    parts: &mut LinParts,
) -> CheckWarnings {
    let mut warnings = Vec::new();
    let result = check_linearization_inner(
        pdf,
        file_bytes,
        true,
        skip_first_page_warning,
        Some((hint_dict, hint_bytes)),
        parts,
        &mut warnings,
    );
    CheckWarnings { warnings, result }
}

fn check_linearization_inner<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    file_bytes: &[u8],
    collect_soft_warnings: bool,
    skip_first_page_warning: bool,
    preloaded_hint: Option<(&ObjectHandle, &[u8])>,
    parts: &mut LinParts,
    warnings: &mut Vec<String>,
) -> std::result::Result<(), LinearizationCheckError> {
    let file_len = file_bytes.len() as u64;

    // -----------------------------------------------------------------------
    // 1. Reuse qpdf's isLinearized candidate boundary. It scans only the
    //    first 1024 bytes and resolves the candidate through the generation-
    //    zero canonical handle; a full-file byte scan would accept a late
    //    object that qpdf rejects.
    // -----------------------------------------------------------------------
    if !pdf.is_linearized().map_err(LinearizationCheckError::from)? {
        return Err(LinearizationCheckError::NotLinearized);
    }
    let first_obj_ref = pdf
        .linearization_candidate_ref()
        .map_err(LinearizationCheckError::from)?
        .ok_or(LinearizationCheckError::NotLinearized)?;
    let first_obj = pdf.get_object_handle(first_obj_ref);
    if !first_obj
        .try_is_dictionary()
        .map_err(LinearizationCheckError::from)?
    {
        return Err(LinearizationCheckError::NotLinearized);
    }

    // `is_linearized` owns qpdf's `/L` rule: an integer `/L` must match the
    // file size, while a missing or non-integer `/L` is not rejected here.

    // -----------------------------------------------------------------------
    // 2. /N must equal the page count
    // -----------------------------------------------------------------------
    let n_obj = first_obj
        .try_get_key(b"/N")
        .map_err(LinearizationCheckError::from)?;
    let n_val = as_u64(&n_obj, "N")?;
    let pages = PageDocumentHelper::new(pdf)
        .get_all_pages()
        .map_err(|e| LinearizationCheckError::Io(Box::new(e)))?;
    let page_count = pages.len() as u64;
    if n_val != page_count {
        fail!("/N ({n_val}) does not match page count ({page_count})");
    }

    // -----------------------------------------------------------------------
    // 3. /O must point to the first page object
    // -----------------------------------------------------------------------
    let o_obj = first_obj
        .try_get_key(b"/O")
        .map_err(LinearizationCheckError::from)?;
    // qpdf's readLinearizationData only requires `/O` to be an integer. When
    // the parameter preflight already reported the soft `/O` mismatch, skip
    // the stricter object-shape validation too: qpdf continues into
    // checkLinearizationInternal without dereferencing the mismatching object.
    // `as_u64` itself must stay inside this guard: it rejects a negative `/O`
    // as a hard error, but qpdf's preflight has already turned a negative
    // `/O` into the soft "first page object (/O) mismatch" warning by the
    // time `skip_first_page_warning` is set, so re-validating it here would
    // reject a file qpdf only warns about.
    // A page-less file is rejected once the hint tables have been read, as
    // qpdf's checkLinearizationInternal does.
    if !skip_first_page_warning && !pages.is_empty() {
        let o_num = as_u64(&o_obj, "O")?;
        // PDF object numbers are u32; an /O value beyond u32::MAX cannot refer
        // to a real object — silently casting with `as u32` would wrap and
        // look up the wrong slot, so reject up front.
        let o_num_u32 =
            u32::try_from(o_num).map_err(|_| LinearizationCheckError::InvalidParam {
                message: format!("/O ({o_num}) does not fit in u32 — invalid object number"),
            })?;
        let o_ref = ObjectRef::new(o_num_u32, 0);
        let o_object = pdf.get_object_handle(o_ref);
        let is_null = o_object
            .try_is_null()
            .map_err(LinearizationCheckError::from)?;
        if !o_object
            .try_is_dictionary()
            .map_err(LinearizationCheckError::from)?
        {
            if is_null {
                fail!("/O ({o_num}) refers to a non-existent object");
            }
            fail!("/O ({o_num}) does not refer to a dictionary");
        }

        let type_obj = o_object
            .try_get_key(b"/Type")
            .map_err(LinearizationCheckError::from)?;
        type_obj
            .try_dereference()
            .map_err(LinearizationCheckError::from)?;
        if let Some(type_name) = type_obj
            .try_as_name()
            .map_err(LinearizationCheckError::from)?
        {
            if type_name != b"Page" {
                fail!(
                    "/O ({o_num}) points to an object with /Type /{} instead of /Page",
                    String::from_utf8_lossy(&type_name)
                );
            }
        } else if type_obj
            .try_is_null()
            .map_err(LinearizationCheckError::from)?
        {
            let parent = o_object
                .try_get_key(b"/Parent")
                .map_err(LinearizationCheckError::from)?;
            let media_box = o_object
                .try_get_key(b"/MediaBox")
                .map_err(LinearizationCheckError::from)?;
            if parent
                .try_is_null()
                .map_err(LinearizationCheckError::from)?
                && media_box
                    .try_is_null()
                    .map_err(LinearizationCheckError::from)?
            {
                // Without /Type, require at least one of the structural keys every
                // Page object must inherit or define.
                fail!(
                    "/O ({o_num}) points to a dictionary with no /Type, /Parent or /MediaBox \
                     — does not look like a Page object"
                );
            } // cov:ignore: qpdf's malformed no-Type failure returns before this brace
        } // cov:ignore: llvm maps this completed conditional cleanup to an unhit brace

        // qpdf records this as a linearization warning in
        // `checkLinearizationInternal` (`QPDF_linearization.cc:419-427`).
        let first_page = pages.first().expect("a page-less file was rejected above");
        let first_page_object = first_page.get_obj_gen().get_obj();
        if u64::try_from(first_page_object).ok() != Some(o_num) {
            if collect_soft_warnings {
                warnings.push("first page object (/O) mismatch".to_owned());
            } else {
                fail!(
                    "/O ({o_num}) does not match the first page object ({})",
                    first_page_object
                );
            }
        }
    }

    // qpdf accepts an omitted or null `/P`, and accepts any integer (including
    // a negative first-page number); only other resolved types are malformed.
    let p_obj = first_obj
        .try_get_key(b"/P")
        .map_err(LinearizationCheckError::from)?;
    p_obj
        .try_dereference()
        .map_err(LinearizationCheckError::from)?;
    if !p_obj.try_is_null().map_err(LinearizationCheckError::from)?
        && p_obj
            .try_as_integer()
            .map_err(LinearizationCheckError::from)?
            .is_none()
    {
        fail!("/P is present but is neither an integer nor null");
    }

    // -----------------------------------------------------------------------
    // 4. /H — primary and optional overflow hint streams must be readable
    // -----------------------------------------------------------------------
    let h_obj = first_obj
        .try_get_key(b"/H")
        .map_err(LinearizationCheckError::from)?;
    h_obj
        .try_dereference()
        .map_err(LinearizationCheckError::from)?;
    let Some(h_items) = h_obj
        .try_as_array()
        .map_err(LinearizationCheckError::from)?
    else {
        fail!("/H is missing or has unexpected format (expected [offset length])");
    };
    if !matches!(h_items.len(), 2 | 4) {
        fail!("linearization dictionary: H has the wrong number of items");
    }
    for (index, item) in h_items.iter().enumerate() {
        let _ = as_u64(item, &format!("H[{index}]"))?;
    }
    let h_offset = as_u64(&h_items[0], "H[0]")?;
    let h_length = as_u64(&h_items[1], "H[1]")?;
    let mut load_checked_hint = |index: usize,
                                 offset: u64,
                                 length: u64|
     -> std::result::Result<_, LinearizationCheckError> {
        if offset >= file_len {
            fail!("/H[{index}] offset ({offset}) is beyond file length ({file_len})");
        }
        let end = offset
            .checked_add(length)
            // cov:ignore-start: parsed PDF integers are i64-backed, so two
            // non-negative values cannot overflow a u64 sum.
            .ok_or_else(|| LinearizationCheckError::InvalidParam {
                message: format!("/H[{index}] offset plus length overflows"),
            })?;
        // cov:ignore-end
        if end > file_len {
            fail!(
                "/H[{index}] offset plus length ({offset}+{length}) extends beyond file length ({file_len})"
            );
        }
        let offset = usize::try_from(offset)
            // cov:ignore-start: only a 32-bit target can reject a parsed u64
            // offset here; the supported CI target is 64-bit.
            .map_err(|_| LinearizationCheckError::InvalidParam {
                message: format!("/H[{index}] offset ({offset}) does not fit in platform usize"),
            })?;
        // cov:ignore-end
        load_hint_stream(pdf, file_bytes, offset, length).map_err(|error| match error {
            crate::Error::Unsupported(message) => LinearizationCheckError::InvalidParam { message },
            error => LinearizationCheckError::Io(Box::new(error)), // cov:ignore: in-memory hint streams cannot produce a reader I/O error
        })
    };

    let (hint_dict, hint_bytes) = if let Some((hint_dict, hint_bytes)) = preloaded_hint {
        // `show-linearization` already performed the qpdf-shaped source read;
        // reuse its resolved dictionary and concatenated decoded bytes.
        (hint_dict.clone(), hint_bytes.to_vec())
    } else {
        let (hint_dict, primary_decompressed) = load_checked_hint(0, h_offset, h_length)?;
        let mut hint_bytes = (*primary_decompressed).clone();
        if h_items.len() == 4 {
            let overflow_offset = as_u64(&h_items[2], "H[2]")?;
            let overflow_length = as_u64(&h_items[3], "H[3]")?;
            if overflow_offset != 0 {
                let (_overflow_dict, overflow_decompressed) =
                    load_checked_hint(2, overflow_offset, overflow_length)?;
                // qpdf's readLinearizationData pipes both streams into one
                // Pl_Buffer before reading /S and /O (`QPDF_linearization.cc:241-245`).
                hint_bytes.extend_from_slice(&overflow_decompressed);
            } // cov:ignore: llvm maps the overflow closure cleanup to this brace
        }
        (hint_dict, hint_bytes)
    };

    let (shared_offset, outline_offset) = read_hint_offsets(&hint_dict).map_err(map_show_error)?;
    if shared_offset >= hint_bytes.len() {
        let offset = pdf.source_last_offset();
        return Err(LinearizationCheckError::Exc(crate::Exc::new(
            crate::ErrorCode::DamagedPdf,
            pdf.input_description(),
            b"linearization hint table",
            i64::try_from(offset).unwrap_or(i64::MAX),
            b"/S (shared object) offset is out of bounds",
        )));
    }
    // cov:ignore-start: an opened PDF page tree cannot contain more than u32::MAX pages on supported targets
    let n_pages = u32::try_from(n_val).map_err(|_| LinearizationCheckError::InvalidParam {
        message: format!("/N ({n_val}) does not fit in u32"),
    })?;
    // cov:ignore-end
    let nobjects = pdf.get_raw_xref_table().len();
    let page_hints = read_h_page_offset(&hint_bytes, n_pages, nobjects)
        .map_err(|error| map_hint_table_error(pdf, error))?;
    let shared_hints = read_h_shared_object(&hint_bytes[shared_offset..], nobjects)
        .map_err(|error| map_hint_table_error(pdf, error))?;
    let outline_hints = match outline_offset {
        Some(offset) => {
            if offset >= hint_bytes.len() {
                fail!("linearization hint table: /O (outline) offset is out of bounds");
            }
            Some(read_h_generic(&hint_bytes[offset..]).map_err(map_show_error)?)
        }
        None => None,
    };

    // qpdf 12.4.4 rejects a linearized file without pages in checkLinearizationInternal, after
    // readLinearizationData has read the hint tables (`QPDF_linearization.cc:855-859`).
    if pages.is_empty() {
        let offset = pdf.source_last_offset();
        return Err(LinearizationCheckError::Exc(crate::Exc::new(
            crate::ErrorCode::DamagedPdf,
            pdf.input_description(),
            b"linearization dictionary",
            i64::try_from(offset).unwrap_or(i64::MAX),
            b"linearized file has no pages",
        )));
    }
    // -----------------------------------------------------------------------
    // 5. /T must point at the whitespace immediately before the first xref
    // item. qpdf's xref parser records that item offset while loading the
    // section (`QPDF.cc:845-869,1110-1120`); checkLinearizationInternal then
    // only seeks to `/T`, skips PDF whitespace, and compares positions
    // (`QPDF_linearization.cc:452-470`).
    // -----------------------------------------------------------------------
    let t_obj = first_obj
        .try_get_key(b"/T")
        .map_err(LinearizationCheckError::from)?;
    let t_val = as_u64(&t_obj, "T")?;
    // qpdf's xref parser already recorded the comparison target. Do not
    // rediscover xref syntax from file bytes here: qpdf's /T check only seeks
    // to /T, skips whitespace, and compares positions.
    let mut file_cursor = t_val;
    if t_val < file_bytes.len() as u64 {
        let mut cursor = t_val as usize;
        // qpdf skips only ' ', '\r' and '\n' here and stops at end of
        // file (`QPDF_linearization.cc:880-891`).
        while cursor < file_bytes.len() && matches!(file_bytes[cursor], b' ' | b'\r' | b'\n') {
            cursor += 1;
        }
        file_cursor = cursor as u64;
    }
    // Each one-byte `InputSource::read` in qpdf's whitespace loop records its
    // start as the source's last offset (`FileInputSource.cc:110-125`).
    pdf.set_source_last_offset(file_cursor);
    let computed = pdf.first_xref_item_offset();
    if file_cursor != computed {
        let message = format!(
            "space before first xref item (/T) mismatch (computed = {computed}; file = {file_cursor})"
        );
        if collect_soft_warnings {
            warnings.push(message);
        } else {
            fail!("/T ({t_val}) does not match the first xref item offset ({computed})");
        }
    }
    // -----------------------------------------------------------------------
    // 5b. Check numbering of compressed objects in each xref section. For
    // linearized files, every compressed object is supposed to be at the end
    // of its containing xref section. qpdf's xref parser already tracked this
    // sticky, document-wide flag while loading the section
    // (`QPDF.cc:1070,1110-1116`); this check only reads it back
    // (`QPDF_linearization.cc:474-481`), unconditionally as a warning --
    // qpdf's own `linearizationWarning` never throws for this condition.
    // -----------------------------------------------------------------------
    if pdf.uncompressed_after_compressed() {
        let message =
            "linearized file contains an uncompressed object after a compressed one in a cross-reference stream"
                .to_string();
        if collect_soft_warnings {
            warnings.push(message);
        } else {
            fail!("{message}");
        }
    }
    // -----------------------------------------------------------------------
    // 5c. qpdf 12.4.3 classifies every object and assigns the linearization
    // parts here, before checking /E (`QPDF_linearization.cc:860-876`). A
    // stop inside the part assignment ends the check; the parts assigned so
    // far stay visible to `--show-linearization`'s dump.
    // -----------------------------------------------------------------------
    let lin_hint =
        calculate_linearization_data(pdf, parts, collect_soft_warnings.then_some(&mut *warnings))?;

    // -----------------------------------------------------------------------
    // 6. /E must match the source extent envelope of qpdf's part 6, not merely
    //    be smaller than EOF.
    // -----------------------------------------------------------------------
    let e_obj = first_obj
        .try_get_key(b"/E")
        .map_err(LinearizationCheckError::from)?;
    let e_val = as_u64(&e_obj, "E")?;
    if e_val >= file_len {
        fail!("/E ({e_val}) must be less than file length ({file_len})");
    }
    // qpdf measures part 6's cached source extents (`QPDF_linearization.cc:
    // 886-897`), starting both values at -1.
    // cov:ignore-start: calculate_linearization_data stops unless part 6 holds exactly the first page
    if parts.part6.is_empty() {
        return Err(LinearizationCheckError::Exc(crate::Exc::new(
            crate::ErrorCode::DamagedPdf,
            pdf.input_description(),
            b"",
            i64::try_from(pdf.source_last_offset()).unwrap_or(i64::MAX),
            b"linearization part 6 unexpectedly empty",
        )));
    }
    // cov:ignore-end
    let mut min_e = -1_i64;
    let mut max_e = -1_i64;
    for object_gen in &parts.part6 {
        let object =
            pdf.get_object_handle_by_raw_identity(object_gen.get_obj(), object_gen.get_gen());
        object
            .try_dereference()
            .map_err(LinearizationCheckError::from)?;
        let (end_before_space, end_after_space) = object.end_offsets();
        min_e = min_e.max(end_before_space);
        max_e = max_e.max(end_after_space);
    }
    // qpdf leaves the envelope at (-1, -1) when part-6 objects have no source
    // extents (`QPDF_linearization.cc:507-521`). In that case its `/E` check
    // emits a warning rather than turning the missing metadata into a fatal
    // parse error; this checker has no logger at this boundary, so it skips
    // only the extent-range comparison and retains all structural checks.
    if min_e >= 0 && max_e >= 0 {
        let min_e = min_e as u64;
        let max_e = max_e as u64;
        if e_val < min_e || e_val > max_e {
            if collect_soft_warnings {
                warnings.push(format!(
                    "end of first page section (/E) mismatch: /E = {e_val}; computed = {min_e}..{max_e}"
                ));
            } else {
                fail!(
                    "/E ({e_val}) does not match the part-6 source extent range ({min_e}..{max_e})"
                );
            }
        }
    }

    // qpdf performs the decoded Page/Shared/Outline hint-table checks after
    // `/E` and after its object-user classification pass
    // (`QPDF_linearization.cc:539-835`). Keep malformed bitstreams as hard
    // errors, while routing structural mismatches through the same soft-warning
    // channel used by qpdf's `linearizationWarning`.
    // qpdf passes the same raw page handles from getAllPages() into both
    // checkHSharedObject and checkHPageOffset (`QPDF_linearization.cc:529-534`);
    // these consumers identify page xref entries by the full QPDFObjGen.
    let page_objgens: Vec<ObjGen> = pages.iter().map(ObjectHandle::get_obj_gen).collect();
    check_hint_tables(
        pdf,
        &page_objgens,
        ComputedHintData::new(parts, lin_hint),
        HintTableCheckInput {
            page_hints: &page_hints,
            shared_hints: &shared_hints,
            outline_hints: outline_hints.as_ref(),
            h_offset,
            h_length,
            file_len,
            collect_soft_warnings,
            warnings: &mut *warnings,
        },
    )?;

    Ok(())
}

/// A qpdf `damagedPDF` raised while loading a linearization hint stream.
///
/// `load_hint_stream` keeps its existing checker-facing error text, while the
/// `show-linearization` route needs the source category and offset that qpdf
/// attaches to the same failure.  Keep both forms at this boundary so the
/// shared loader does not make either consumer reconstruct context from a
/// free-form message.
pub(crate) struct HintStreamDamage {
    pub(crate) object: &'static str,
    pub(crate) offset: u64,
    pub(crate) detail: String,
    legacy: String,
}

impl HintStreamDamage {
    fn new(
        object: &'static str,
        offset: u64,
        detail: impl Into<String>,
        legacy: impl Into<String>,
    ) -> Self {
        Self {
            object,
            offset,
            detail: detail.into(),
            legacy: legacy.into(),
        }
    }
}

pub(crate) enum HintStreamLoadError {
    Damage(HintStreamDamage),
    Core(crate::Error),
}

impl From<crate::Error> for HintStreamLoadError {
    fn from(error: crate::Error) -> Self {
        Self::Core(error)
    }
}

/// Resolve and decode the hint stream object at `offset` through the canonical
/// object/stream route, preserving the checker-facing error messages.
///
/// The qpdf damage context used by `show-linearization` is retained internally
/// by [`load_hint_stream_with_damage`].
pub(crate) fn load_hint_stream<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    file_bytes: &[u8],
    offset: usize,
    expected_h_length: u64,
) -> Result<(ObjectHandle, Rc<Vec<u8>>)> {
    load_hint_stream_with_damage(pdf, file_bytes, offset, expected_h_length).map_err(|error| {
        match error {
            HintStreamLoadError::Damage(damage) => crate::Error::Unsupported(damage.legacy),
            HintStreamLoadError::Core(error) => error,
        }
    })
}

/// Resolve and decode a hint stream while retaining qpdf's `damagedPDF`
/// category and source offset for `--show-linearization` warning formatting.
///
/// This mirrors `readHintStream` and `readObjectAtOffset` from
/// `libqpdf/QPDF_linearization.cc:283-322` and `libqpdf/QPDF.cc:1542-1636`.
pub(crate) fn load_hint_stream_with_damage<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    file_bytes: &[u8],
    offset: usize,
    expected_h_length: u64,
) -> std::result::Result<(ObjectHandle, Rc<Vec<u8>>), HintStreamLoadError> {
    // The raw byte slice is used only to identify the object reference at
    // `/H[0]`. The object itself is then resolved as an [`ObjectHandle`], its
    // qpdf source extents are used for the `/H[1]` check, and `get_stream_data`
    // runs the specialized stream pipeline. This mirrors qpdf's
    // `readHintStream` boundary (`QPDF_linearization.cc:245-321`) without
    // materializing a separate stream value.
    // /H[0] must point exactly at the `N G obj` header (after at most a few
    // leading whitespace bytes).  A loose scan that just searches for `obj`
    // anywhere in a window would accept misaligned offsets that happen to
    // sit near another object header — which is precisely the kind of
    // corruption we want to detect.
    const SCAN_WINDOW: usize = 64;
    if offset >= file_bytes.len() {
        return Err(HintStreamLoadError::Damage(HintStreamDamage::new(
            "linearization hint stream",
            offset as u64,
            "expected n n obj",
            format!(
                "/H[0] offset ({offset}) is beyond file length ({})",
                file_bytes.len()
            ),
        )));
    }
    let scan_end = offset.saturating_add(SCAN_WINDOW).min(file_bytes.len());
    let window = &file_bytes[offset..scan_end];

    let Some((obj_num, obj_gen)) = parse_obj_header_at(window) else {
        return Err(HintStreamLoadError::Damage(HintStreamDamage::new(
            "linearization hint stream",
            offset as u64,
            "expected n n obj",
            format!(
                "/H[0] offset ({offset}) does not point at an indirect object header \
                 (expected `N G obj`)"
            ),
        )));
    };

    // Resolve the object via the Pdf handle.  Use the parsed generation so a
    // hint stream with a non-zero generation (e.g. after incremental update)
    // is still locatable.
    let hint_ref = ObjectRef::new(obj_num, obj_gen);
    let (hint_obj, hint_object_damage_offset) = pdf.resolve_at_offset_with_description(
        offset as u64,
        hint_ref,
        b"linearization hint stream",
    )?;
    // qpdf's readHintStream supplies no explicit offset for this damage. The
    // resolver returns the operation-specific last offset; retain the source
    // seam as a defensive fallback for recovered empty objects without a
    // trailing token.
    let Some(hint_dict) = hint_obj.as_stream_dict() else {
        if hint_obj.try_is_null()? {
            return Err(HintStreamLoadError::Damage(HintStreamDamage::new(
                "linearization dictionary",
                // cov:ignore: recovered empty objects without a trailing token are a defensive resolver fallback
                hint_object_damage_offset.unwrap_or_else(|| pdf.source_last_offset()), // cov:ignore: recovered empty objects without a trailing token are a defensive resolver fallback
                "hint table is not a stream",
                format!(
                    "hint stream object {obj_num} {obj_gen} (at /H[0] offset {offset}) does not exist"
                ),
            )));
        }
        return Err(HintStreamLoadError::Damage(HintStreamDamage::new(
            "linearization dictionary",
            hint_object_damage_offset.unwrap_or_else(|| pdf.source_last_offset()),
            "hint table is not a stream",
            format!(
                "hint stream object {obj_num} {obj_gen} (at /H[0] offset {offset}) is not a stream"
            ),
        )));
    };

    // qpdf's readHintStream checks the object end span, but if /Length is an
    // indirect object immediately after the stream it checks the length
    // object's extent instead (`QPDF_linearization.cc:269-294`).
    let (mut end_before_space, mut end_after_space) = hint_obj.end_offsets();
    let length_obj = hint_dict.try_get_key(b"/Length")?;
    if length_obj.object_ref().is_some() {
        length_obj.try_dereference()?;
        (end_before_space, end_after_space) = length_obj.end_offsets();
    }
    // cov:ignore-start: the canonical resolver rejects an unresolved indirect
    // `/Length` while parsing the stream, so a parsed stream always has extents.
    if end_before_space < 0 || end_after_space < 0 {
        return Err(HintStreamLoadError::Core(crate::Error::Unsupported(
            format!("hint stream object {obj_num} {obj_gen} has no source extent"),
        )));
    }
    // cov:ignore-end
    // cov:ignore-start: u64 -> usize conversion can fail only on 32-bit
    // targets for a value above usize::MAX; the supported CI target is 64-bit.
    let expected_h_length_usize = usize::try_from(expected_h_length).map_err(|_| {
        crate::Error::Unsupported(format!(
            "/H[1] ({expected_h_length}) does not fit in platform usize"
        ))
    })?;
    // cov:ignore-end
    let computed_end = offset.checked_add(expected_h_length_usize).ok_or_else(|| {
        crate::Error::Unsupported(format!(
            "/H[0] ({offset}) plus /H[1] ({expected_h_length}) overflows"
        ))
    })?;
    if end_before_space >= 0
        && end_after_space >= 0
        && (i64::try_from(computed_end).unwrap_or(i64::MAX) < end_before_space
            || i64::try_from(computed_end).unwrap_or(i64::MAX) > end_after_space)
    {
        return Err(HintStreamLoadError::Damage(HintStreamDamage::new(
            "linearization dictionary",
            pdf.source_last_offset(),
            "hint table length mismatch",
            format!(
                "/H[1] ({expected_h_length}) does not match hint stream object span \
                 {end_before_space}..{end_after_space} from offset {offset}"
            ),
        )));
    }

    let decoded = hint_obj.get_stream_data(DecodeLevel::Specialized)?;
    Ok((hint_dict, decoded))
}

fn parse_obj_header_at(window: &[u8]) -> Option<(u32, u16)> {
    // Skip leading whitespace.
    let mut i = 0;
    while i < window.len() && is_pdf_whitespace(window[i]) {
        i += 1;
    }

    // Object number digits.
    let num_start = i;
    while i < window.len() && window[i].is_ascii_digit() {
        i += 1;
    }
    if i == num_start {
        return None;
    }
    let obj_num: u32 = std::str::from_utf8(&window[num_start..i])
        .ok()?
        .parse()
        .ok()?;

    // One-or-more PDF whitespace bytes between the number and generation.
    // ISO 32000-1 §7.2.3 admits any non-empty whitespace sequence (space,
    // tab, CR, LF, FF, NUL).
    if i >= window.len() || !is_pdf_whitespace(window[i]) {
        return None;
    }
    while i < window.len() && is_pdf_whitespace(window[i]) {
        i += 1;
    }

    // Generation digits.
    let gen_start = i;
    while i < window.len() && window[i].is_ascii_digit() {
        i += 1;
    }
    if i == gen_start {
        return None;
    }
    let obj_gen: u16 = std::str::from_utf8(&window[gen_start..i])
        .ok()?
        .parse()
        .ok()?;

    // One-or-more PDF whitespace bytes before the `obj` keyword.
    if i >= window.len() || !is_pdf_whitespace(window[i]) {
        return None;
    }
    while i < window.len() && is_pdf_whitespace(window[i]) {
        i += 1;
    }

    // The `obj` keyword.
    if window.get(i..i + 3) != Some(b"obj") {
        return None;
    }
    i += 3;

    // The keyword must end at a PDF whitespace byte (or EOF). Without this
    // post-token check the parser would also accept `object` and surface a
    // bogus `(num, gen)` pair to `find_first_object_ref`.
    match window.get(i) {
        None => {}
        Some(&b) if is_pdf_whitespace(b) => {}
        _ => return None,
    }

    Some((obj_num, obj_gen))
}

/// Test-only fixture transform for qpdf's otherwise rarely emitted four-item
/// `/H` form. The linearization writer reserves whitespace after the parameter
/// dictionary; consume that padding while inserting a second copy of the
/// primary stream's offset/length, so every existing object and xref offset
/// remains unchanged.
#[cfg(test)]
pub(crate) fn add_overflow_hint_items_for_test(mut bytes: Vec<u8>) -> Vec<u8> {
    fn token_range(bytes: &[u8], mut cursor: usize) -> (usize, usize) {
        while cursor < bytes.len() && is_pdf_whitespace(bytes[cursor]) {
            cursor += 1;
        }
        let start = cursor;
        while cursor < bytes.len() && !is_pdf_whitespace(bytes[cursor]) && bytes[cursor] != b']' {
            cursor += 1;
        }
        (start, cursor)
    }

    let h_key = b"/H [";
    let h_key_start = bytes
        .windows(h_key.len())
        .position(|window| window == h_key)
        .expect("linearization parameter dictionary has /H array");
    let h_values_start = h_key_start + h_key.len();
    let (h0_start, h0_end) = token_range(&bytes, h_values_start);
    let (h1_start, h1_end) = token_range(&bytes, h0_end);
    let close = h1_end
        + bytes[h1_end..]
            .iter()
            .position(|&byte| byte == b']')
            .expect("linearization /H array terminator");
    let param_end = close
        + bytes[close..]
            .windows(b"endobj".len())
            .position(|window| window == b"endobj")
            .expect("linearization parameter endobj")
        + b"endobj".len();

    let insertion = {
        let mut value = Vec::with_capacity(2 + h0_end - h0_start + h1_end - h1_start);
        value.push(b' ');
        value.extend_from_slice(&bytes[h0_start..h0_end]);
        value.push(b' ');
        value.extend_from_slice(&bytes[h1_start..h1_end]);
        value
    };
    let delta = insertion.len();
    let padding_boundary = param_end
        + bytes[param_end..]
            .iter()
            .position(|&byte| !is_pdf_whitespace(byte))
            .expect("non-whitespace after the parameter dictionary");
    assert!(padding_boundary >= delta, "parameter padding is too short");
    assert!(
        bytes[padding_boundary - delta..padding_boundary]
            .iter()
            .all(|&byte| is_pdf_whitespace(byte)),
        "parameter dictionary has no trailing padding for /H overflow fixture"
    );

    bytes.splice(close..close, insertion);
    assert!(
        bytes[padding_boundary..padding_boundary + delta]
            .iter()
            .all(|&byte| is_pdf_whitespace(byte)),
        "inserted /H overflow fixture did not land in parameter padding"
    );
    bytes.drain(padding_boundary..padding_boundary + delta);
    bytes
}

// ---------------------------------------------------------------------------
// Convenience: check a file given raw bytes (for library tests)
// ---------------------------------------------------------------------------

/// Check linearization using raw bytes (opens a `Pdf` from a `Cursor`).
///
/// This is a convenience wrapper for tests that already have the PDF in memory.
///
/// # Errors
///
/// Returns [`LinearizationCheckError::Io`] when opening the [`Pdf`] from the
/// in-memory bytes fails. Otherwise propagates any error from
/// [`check_linearization`].
pub fn check_linearization_bytes(file_bytes: &[u8]) -> CheckResult {
    use std::io::Cursor;
    let mut pdf = Pdf::open(Cursor::new(file_bytes.to_vec()))
        .map_err(|e| LinearizationCheckError::Io(Box::new(e)))?;
    check_linearization(&mut pdf, file_bytes)
}

// ---------------------------------------------------------------------------
// Public wrapper that accepts a path (used by CLI)
// ---------------------------------------------------------------------------

/// Check linearization of the PDF at `path`.
///
/// Reads the file, opens a [`Pdf`], and runs all structural checks.
/// Returns a human-readable [`LinearizationCheckError`] on failure.
///
/// # Errors
///
/// Returns [`LinearizationCheckError::Io`] when reading the file at `path` or
/// opening the [`Pdf`] fails. Otherwise propagates any error from
/// [`check_linearization`].
pub fn check_linearization_path(
    path: &std::path::Path,
) -> std::result::Result<(), LinearizationCheckError> {
    let file_bytes = std::fs::read(path)?;
    let mut pdf = Pdf::open(BufReader::new(std::io::Cursor::new(file_bytes.clone())))
        .map_err(|e| LinearizationCheckError::Io(Box::new(e)))?;
    check_linearization(&mut pdf, &file_bytes)
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::{
        check_hint_tables, check_linearization_warnings, compute_hint_data, length_next_n,
        load_hint_stream_with_damage, HintTableCheckInput, LinearizationCheckError,
    };
    use crate::linearization::show::{HPageOffset, HSharedObject};
    use crate::object_handle::ObjectValue;
    use crate::{ObjGen, ObjectHandle, PageDocumentHelper, PageInput, Pdf, XrefEntry};
    use std::collections::BTreeMap;
    use std::io::Cursor;

    fn check_hint_tables_computing(
        pdf: &mut Pdf<Cursor<Vec<u8>>>,
        pages: &[ObjGen],
        input: HintTableCheckInput<'_>,
    ) -> std::result::Result<(), LinearizationCheckError> {
        let computed = compute_hint_data(pdf).expect("compute hint data");
        check_hint_tables(pdf, pages, computed, input)
    }

    struct LinearizedTwoPageInputs {
        file_bytes: Vec<u8>,
        pdf: Pdf<Cursor<Vec<u8>>>,
        pages: Vec<ObjGen>,
        page_hints: HPageOffset,
        shared_hints: HSharedObject,
    }

    fn linearized_two_page_inputs() -> LinearizedTwoPageInputs {
        let file_bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/linearized-two-page.pdf"
        ))
        .to_vec();
        let mut pdf = Pdf::open(Cursor::new(file_bytes.clone())).expect("fixture should open");
        let (hint_dict, hint_bytes) =
            super::load_hint_stream(&mut pdf, &file_bytes, 601, 128).expect("hint stream loads");
        let (shared_offset, outline_offset) =
            crate::linearization::show::read_hint_offsets(&hint_dict).expect("hint offsets decode");
        let page_hints = crate::linearization::show::read_h_page_offset(
            &hint_bytes[..shared_offset],
            2,
            usize::MAX,
        )
        .expect("page hints decode");
        let shared_end = outline_offset.unwrap_or(hint_bytes.len());
        let shared_hints = crate::linearization::show::read_h_shared_object(
            &hint_bytes[shared_offset..shared_end],
            usize::MAX,
        )
        .expect("shared hints decode");
        let pages = {
            let mut helper = PageDocumentHelper::new(&mut pdf);
            helper
                .get_all_pages()
                .expect("enumerate pages")
                .iter()
                .map(ObjectHandle::get_obj_gen)
                .collect()
        };
        LinearizedTwoPageInputs {
            file_bytes,
            pdf,
            pages,
            page_hints,
            shared_hints,
        }
    }

    fn fixture_hint_input<'a>(
        file_bytes: &'a [u8],
        page_hints: &'a HPageOffset,
        shared_hints: &'a HSharedObject,
        warnings: &'a mut Vec<String>,
    ) -> HintTableCheckInput<'a> {
        HintTableCheckInput {
            page_hints,
            shared_hints,
            outline_hints: None,
            h_offset: 601,
            h_length: 128,
            file_len: file_bytes.len() as u64,
            collect_soft_warnings: true,
            warnings,
        }
    }

    struct Lin3Inputs {
        file_bytes: Vec<u8>,
        pdf: Pdf<Cursor<Vec<u8>>>,
        pages: Vec<ObjGen>,
        page_hints: HPageOffset,
        shared_hints: HSharedObject,
        outline_hints: crate::linearization::show::HGeneric,
    }

    // qpdf's lin3.pdf: linearized with an outline hint table (`/H [ 1142 210 ]`).
    fn lin3_inputs() -> Lin3Inputs {
        let file_bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/qpdf12-linearization/lin3.pdf"
        ))
        .to_vec();
        let mut pdf = Pdf::open(Cursor::new(file_bytes.clone())).expect("fixture should open");
        let (hint_dict, hint_bytes) =
            super::load_hint_stream(&mut pdf, &file_bytes, 1142, 210).expect("hint stream loads");
        let (shared_offset, outline_offset) =
            crate::linearization::show::read_hint_offsets(&hint_dict).expect("hint offsets decode");
        let outline_offset = outline_offset.expect("lin3 has an outline hint table");
        let pages: Vec<ObjGen> = {
            let mut helper = PageDocumentHelper::new(&mut pdf);
            helper
                .get_all_pages()
                .expect("enumerate pages")
                .iter()
                .map(ObjectHandle::get_obj_gen)
                .collect()
        };
        let page_hints = crate::linearization::show::read_h_page_offset(
            &hint_bytes[..shared_offset],
            u32::try_from(pages.len()).expect("page count"),
            usize::MAX,
        )
        .expect("page hints decode");
        let shared_hints = crate::linearization::show::read_h_shared_object(
            &hint_bytes[shared_offset..outline_offset],
            usize::MAX,
        )
        .expect("shared hints decode");
        let outline_hints =
            crate::linearization::show::read_h_generic(&hint_bytes[outline_offset..])
                .expect("outline hints decode");
        Lin3Inputs {
            file_bytes,
            pdf,
            pages,
            page_hints,
            shared_hints,
            outline_hints,
        }
    }

    fn lin3_check(
        inputs: &mut Lin3Inputs,
        outline_hints: &crate::linearization::show::HGeneric,
        mutate: impl FnOnce(&mut Pdf<Cursor<Vec<u8>>>),
        warnings: &mut Vec<String>,
    ) -> std::result::Result<(), LinearizationCheckError> {
        let computed = compute_hint_data(&mut inputs.pdf).expect("compute hint data");
        mutate(&mut inputs.pdf);
        let input = HintTableCheckInput {
            page_hints: &inputs.page_hints,
            shared_hints: &inputs.shared_hints,
            outline_hints: Some(outline_hints),
            h_offset: 1142,
            h_length: 210,
            file_len: inputs.file_bytes.len() as u64,
            collect_soft_warnings: true,
            warnings,
        };
        check_hint_tables(&mut inputs.pdf, &inputs.pages, computed, input)
    }

    fn outline_warnings(warnings: &[String]) -> Vec<&str> {
        warnings
            .iter()
            .map(String::as_str)
            .filter(|warning| warning.to_ascii_lowercase().contains("outline"))
            .collect()
    }

    #[test]
    fn outline_hint_table_reports_qpdf_offset_and_length_mismatches() {
        let mut inputs = lin3_inputs();
        let hints = inputs.outline_hints.clone();
        let mut warnings = Vec::new();
        lin3_check(&mut inputs, &hints, |_| {}, &mut warnings).expect("check runs");
        // qpdf 12.4.3 lin3-check.out lines 64-65.
        assert_eq!(
            outline_warnings(&warnings),
            [
                "incorrect offset in outlines table: hint table = 1627; computed = 1547",
                "incorrect length in outlines table: hint table = 1988; computed = 1936",
            ]
        );
    }

    #[test]
    fn outline_hint_table_with_a_direct_outlines_root_warns_and_stops_checking() {
        let mut inputs = lin3_inputs();
        let hints = inputs.outline_hints.clone();
        let mut warnings = Vec::new();
        lin3_check(
            &mut inputs,
            &hints,
            |pdf| {
                let root = pdf.root_handle().expect("root");
                root.replace_key(b"/Outlines", ObjectHandle::dictionary(Vec::new()))
                    .expect("replace /Outlines");
            },
            &mut warnings,
        )
        .expect("check runs");
        assert_eq!(
            outline_warnings(&warnings),
            ["/Outlines key of root dictionary is not indirect"]
        );
    }

    #[test]
    fn outline_hint_table_with_an_unknown_outlines_object_stops() {
        let mut inputs = lin3_inputs();
        let hints = inputs.outline_hints.clone();
        let mut warnings = Vec::new();
        let error = lin3_check(
            &mut inputs,
            &hints,
            |pdf| {
                let missing = pdf.get_object_handle(crate::ObjectRef::new(9999, 0));
                let root = pdf.root_handle().expect("root");
                root.replace_key(b"/Outlines", missing)
                    .expect("replace /Outlines");
            },
            &mut warnings,
        )
        .expect_err("an outlines object outside the xref table stops the check");
        assert!(matches!(
            &error,
            LinearizationCheckError::Exc(exc)
                if exc.get_message_detail() == b"unknown object in outlines hint table"
        ));
    }

    #[test]
    fn outline_hint_table_with_a_wrong_first_object_warns() {
        let mut inputs = lin3_inputs();
        let mut hints = inputs.outline_hints.clone();
        hints.first_object += 1;
        let mut warnings = Vec::new();
        lin3_check(&mut inputs, &hints, |_| {}, &mut warnings).expect("check runs");
        assert_eq!(
            outline_warnings(&warnings),
            ["incorrect first object number in outline hints table."]
        );
    }

    #[test]
    fn outline_hint_table_with_a_wrong_object_count_warns() {
        let mut inputs = lin3_inputs();
        let mut hints = inputs.outline_hints.clone();
        hints.nobjects += 1;
        let mut warnings = Vec::new();
        lin3_check(&mut inputs, &hints, |_| {}, &mut warnings).expect("check runs");
        assert_eq!(
            outline_warnings(&warnings),
            ["incorrect object count in outline hint table"]
        );
    }

    #[test]
    fn compute_hint_data_stops_on_a_first_page_inside_an_object_stream() {
        // Pages 3 and 5 live in object stream 7; page 3 also points back at
        // the /Pages node from /PieceInfo and has a content stream with an
        // indirect /DecodeParms.
        let file_bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/lin-data-objstm-pages.pdf"
        ))
        .to_vec();
        let mut pdf = Pdf::open(Cursor::new(file_bytes)).expect("fixture should open");
        // The first page maps to its container, which qpdf's
        // calculateLinearizationData does not count as the page dictionary.
        let error = compute_hint_data(&mut pdf)
            .err()
            .expect("a compressed first page cannot be linearized");
        assert_eq!(
            error.to_string(),
            "unsupported PDF feature: offset 196: part 6 has other than exactly one object (first page dictionary)"
        );
    }

    fn compute_hint_data_error(fixture: &str) -> String {
        let path = format!(
            "{}/../../tests/fixtures/compat/{fixture}",
            env!("CARGO_MANIFEST_DIR")
        );
        let mut pdf = Pdf::open(Cursor::new(std::fs::read(path).expect("read fixture")))
            .expect("fixture should open");
        compute_hint_data(&mut pdf)
            .err()
            .expect("the layout cannot be linearized")
            .to_string()
    }

    #[test]
    // Pages 2 and 3 share object stream 6, so the container is shared between
    // them and page 2 has no private page object of its own.
    fn compute_hint_data_stops_when_later_pages_share_an_object_stream() {
        assert_eq!(
            compute_hint_data_error("lin-data-later-pages-share-objstm.pdf"),
            "unsupported PDF feature: offset 259: unable to linearize page 1"
        );
    }

    #[test]
    fn compute_hint_data_counts_a_direct_outlines_dictionary_as_the_outlines_object() {
        let mut inputs = lin3_inputs();
        let root = inputs.pdf.root_handle().expect("root");
        let outlines = root.try_get_key(b"/Outlines").expect("/Outlines");
        let first = outlines.try_get_key(b"/First").expect("/First");
        root.replace_key(
            b"/Outlines",
            ObjectHandle::dictionary(vec![(b"/First".to_vec(), first.clone())]),
        )
        .expect("replace /Outlines");
        let computed = compute_hint_data(&mut inputs.pdf).expect("compute hint data");
        // Like qpdf's optimize, the direct /Outlines dictionary is made
        // indirect first (lin3 has 111 objects, so it becomes object 112) and
        // starts the outline hint table.
        assert_ne!(first.get_obj_gen().get_obj(), 0);
        assert_eq!(computed.outline_first_object, 112);
        assert!(computed.outline_nobjects > 0);
    }

    #[test]
    fn qpdf_exception_conversion_preserves_structured_display() {
        let check_error = LinearizationCheckError::from(crate::Error::Exc(crate::Exc::new(
            crate::ErrorCode::DamagedPdf,
            b"input.pdf",
            b"trailer",
            7,
            b"broken trailer",
        )));

        assert!(matches!(
            &check_error,
            LinearizationCheckError::Exc(error)
                if error.get_filename() == b"input.pdf"
                    && error.get_object() == b"trailer"
                    && error.get_file_position() == 7
                    && error.get_message_detail() == b"broken trailer"
        ));
        assert_eq!(
            check_error.to_string(),
            "input.pdf (trailer, offset 7): broken trailer"
        );
    }

    #[test]
    fn length_next_n_rejects_object_number_wrap() {
        let mut pdf = Pdf::empty().expect("empty PDF");
        let mut warnings = Vec::new();
        let error = length_next_n(
            &mut pdf,
            &BTreeMap::new(),
            i32::MAX - 1,
            3,
            3,
            true,
            &mut warnings,
        )
        .expect_err("a hint sequence that wraps u32 must be rejected");

        assert!(matches!(
            error,
            LinearizationCheckError::InvalidParam { message }
                if message == "object sequence starting at 2147483646 overflows qpdf int"
        ));
        assert_eq!(
            warnings.len(),
            2,
            "the two missing entries precede the wrap"
        );
    }

    #[test]
    fn shared_hint_values_use_qpdf_signed_int_conversion() {
        assert_eq!(super::qpdf_hint_i32(0x7fff_ffff), i32::MAX);
        assert_eq!(super::qpdf_hint_i32(0x8000_0000), i32::MIN);
        assert_eq!(super::qpdf_hint_i32(u64::from(u32::MAX)), -1);
        assert_eq!(super::qpdf_hint_i32(0xffff), 65_535);
        assert_eq!(super::qpdf_shared_object_count(u64::from(u32::MAX)), 0);
        assert!(super::qpdf_shared_object_count(0x8000_0000) < 0);
    }

    #[test]
    fn linearization_offset_follows_one_object_stream_level() {
        let object = ObjGen::new(1, 0);
        let stream = ObjGen::new(2, 0);
        let xref = BTreeMap::from([
            (
                object,
                XrefEntry::Compressed {
                    stream: 2,
                    index: 0,
                },
            ),
            (stream, XrefEntry::Uncompressed { offset: 42 }),
        ]);
        let pdf = Pdf::empty().expect("empty PDF");
        assert_eq!(
            super::linearization_offset(&pdf, &xref, object)
                .expect("follow the compressed entry to its object stream"),
            42
        );

        let nested = BTreeMap::from([
            (
                object,
                XrefEntry::Compressed {
                    stream: 2,
                    index: 0,
                },
            ),
            (
                stream,
                XrefEntry::Compressed {
                    stream: 1,
                    index: 0,
                },
            ),
        ]);
        let error = super::linearization_offset(&pdf, &nested, object)
            .expect_err("an object stream inside an object stream is rejected");
        assert!(matches!(
            error,
            LinearizationCheckError::Exc(error) if error.get_message_detail()
                == b"the object stream containing an object is itself contained in an object stream".as_slice()
        ));
        let error = super::linearization_offset(&pdf, &BTreeMap::new(), object)
            .expect_err("a missing entry is neither type 1 nor type 2");
        assert!(matches!(
            error,
            LinearizationCheckError::Exc(error) if error.get_message_detail()
                == b"getLinearizationOffset called for xref entry not of type 1 or 2".as_slice()
        ));
    }

    #[test]
    fn length_next_n_rejects_a_hint_count_larger_than_the_file_bound() {
        let mut pdf = Pdf::empty().expect("empty PDF");
        let mut warnings = Vec::new();
        let error = length_next_n(&mut pdf, &BTreeMap::new(), 1, 1, 0, true, &mut warnings)
            .expect_err("a positive object count cannot fit a zero-length input");
        assert!(matches!(
            error,
            LinearizationCheckError::InvalidParam { message }
                if message == "hint table object count 1 exceeds bound 0"
        ));
    }

    #[test]
    fn check_linearization_accepts_the_two_page_hint_fixture_cleanly() {
        let file_bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/linearized-two-page.pdf"
        ));
        let mut pdf = Pdf::open(Cursor::new(file_bytes.to_vec())).expect("fixture should open");
        let warnings = check_linearization_warnings(&mut pdf, file_bytes, false)
            .into_result()
            .expect("the two-page fixture should pass all hint checks");
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    }

    #[test]
    fn check_hint_tables_warns_when_shared_total_is_below_first_page_count() {
        let LinearizedTwoPageInputs {
            file_bytes,
            mut pdf,
            pages,
            mut page_hints,
            mut shared_hints,
        } = linearized_two_page_inputs();
        shared_hints.nshared_total = 0;
        for entry in &mut page_hints.entries {
            entry.nshared_objects = 0;
            entry.shared_identifiers.clear();
            entry.shared_numerators.clear();
        }

        let mut warnings = Vec::new();
        check_hint_tables_computing(
            &mut pdf,
            &pages,
            fixture_hint_input(&file_bytes, &page_hints, &shared_hints, &mut warnings),
        )
        .expect("the malformed count is a soft qpdf warning");
        assert_eq!(
            warnings[0],
            "shared object hint table: ntotal < nfirst_page"
        );
    }

    #[test]
    fn check_hint_tables_warns_for_a_mismatched_first_shared_object_number() {
        let LinearizedTwoPageInputs {
            file_bytes,
            mut pdf,
            pages,
            mut page_hints,
            mut shared_hints,
        } = linearized_two_page_inputs();
        let mut computed = compute_hint_data(&mut pdf).expect("compute page users");
        // Exercise the Part-8 verifier boundary with an object that has a real
        // raw xref row; the production classifier is covered separately.
        computed.part8_objects = vec![pages[1]];
        for entry in &mut page_hints.entries {
            entry.nshared_objects = 0;
            entry.shared_identifiers.clear();
            entry.shared_numerators.clear();
        }
        shared_hints.nshared_first_page = 0;
        shared_hints.nshared_total = 1;
        shared_hints.first_shared_obj = u64::try_from(pages[0].get_obj()).unwrap();
        shared_hints.entries.truncate(1);

        let mut warnings = Vec::new();
        check_hint_tables(
            &mut pdf,
            &pages,
            computed,
            fixture_hint_input(&file_bytes, &page_hints, &shared_hints, &mut warnings),
        )
        .expect("a wrong shared object number is a soft qpdf warning");
        assert!(warnings.iter().any(|warning| {
            warning == "first shared object number mismatch: hint table = 8; computed = 1"
        }));
    }

    #[test]
    fn check_hint_tables_casts_high_bit_shared_object_number_like_qpdf() {
        let LinearizedTwoPageInputs {
            file_bytes,
            mut pdf,
            pages,
            mut page_hints,
            mut shared_hints,
        } = linearized_two_page_inputs();
        let mut computed = compute_hint_data(&mut pdf).expect("compute page users");
        computed.part8_objects = vec![pages[1]];
        for entry in &mut page_hints.entries {
            entry.nshared_objects = 0;
            entry.shared_identifiers.clear();
            entry.shared_numerators.clear();
        }
        shared_hints.nshared_first_page = 0;
        shared_hints.nshared_total = 1;
        shared_hints.first_shared_obj = u64::from(u32::MAX);
        shared_hints.entries.truncate(1);

        let mut warnings = Vec::new();
        let error = check_hint_tables(
            &mut pdf,
            &pages,
            computed,
            fixture_hint_input(&file_bytes, &page_hints, &shared_hints, &mut warnings),
        )
        .expect_err("qpdf treats an unknown first shared object as a hard error");
        assert!(matches!(
            error,
            LinearizationCheckError::Exc(error)
                if error.get_message_detail() == b"unknown object in shared object hint table".as_slice()
        ));
        assert!(warnings.iter().any(|warning| {
            warning == "first shared object number mismatch: hint table = -1; computed = 1"
        }));
    }

    #[test]
    fn check_hint_tables_treats_negative_shared_group_count_as_empty_like_qpdf() {
        let LinearizedTwoPageInputs {
            file_bytes,
            mut pdf,
            pages,
            mut page_hints,
            mut shared_hints,
        } = linearized_two_page_inputs();
        for entry in &mut page_hints.entries {
            entry.nshared_objects = 0;
            entry.shared_identifiers.clear();
            entry.shared_numerators.clear();
        }
        shared_hints.nshared_first_page = 1;
        shared_hints.nshared_total = 1;
        shared_hints.entries.truncate(1);
        shared_hints.entries[0].nobjects_minus_one = 0x8000_0000;

        let mut warnings = Vec::new();
        check_hint_tables_computing(
            &mut pdf,
            &pages,
            fixture_hint_input(&file_bytes, &page_hints, &shared_hints, &mut warnings),
        )
        .expect("a negative malformed count contributes no object extents");
        assert!(
            warnings.iter().any(|warning| {
                warning == "shared object 0 length mismatch: hint table = 190; computed = 0"
            }),
            "{warnings:?}"
        );
    }

    #[test]
    fn check_hint_tables_reports_a_page_shared_identifier_missing_from_shared_table() {
        let LinearizedTwoPageInputs {
            file_bytes,
            mut pdf,
            pages,
            page_hints,
            mut shared_hints,
        } = linearized_two_page_inputs();
        shared_hints.nshared_total = 0;
        shared_hints.nshared_first_page = 0;
        shared_hints.entries.clear();

        let mut warnings = Vec::new();
        let error = check_hint_tables_computing(
            &mut pdf,
            &pages,
            fixture_hint_input(&file_bytes, &page_hints, &shared_hints, &mut warnings),
        )
        .expect_err("page hint identifiers must resolve through the shared table");
        assert!(
            matches!(
                &error,
                LinearizationCheckError::Exc(error)
                    if error.get_message_detail()
                        == b"unable to get object 2 for item in shared objects hint table".as_slice()
                        && error.get_file_position() == 0
            ),
            "{error:?}"
        );
    }

    #[test]
    fn check_hint_tables_warns_for_page_object_count_mismatch() {
        let LinearizedTwoPageInputs {
            file_bytes,
            mut pdf,
            pages,
            mut page_hints,
            shared_hints,
        } = linearized_two_page_inputs();
        page_hints.min_nobjects += 1;

        let mut warnings = Vec::new();
        check_hint_tables_computing(
            &mut pdf,
            &pages,
            fixture_hint_input(&file_bytes, &page_hints, &shared_hints, &mut warnings),
        )
        .expect("page object-count mismatches are soft qpdf warnings");
        assert!(warnings.iter().any(|warning| {
            warning.starts_with("object count mismatch for page 0: hint table = 5;")
        }));
    }

    #[test]
    fn load_hint_stream_uses_qpdf_description_route_for_valid_fixture() {
        let file_bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/linearized-one-page.pdf"
        ));
        let mut pdf = Pdf::open(Cursor::new(file_bytes.to_vec())).expect("fixture should open");

        let result = load_hint_stream_with_damage(&mut pdf, file_bytes, 601, 118);
        assert!(
            result.is_ok(),
            "the fixture hint stream should resolve and decode"
        );
        let (_hint_dict, decoded) = result.ok().unwrap();
        assert!(!decoded.is_empty());
    }

    #[test]
    fn load_hint_stream_propagates_offset_resolver_failure() {
        let file_bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/linearized-one-page.pdf"
        ));
        let mut pdf = Pdf::empty().expect("empty PDF should be constructible");

        assert!(matches!(
            load_hint_stream_with_damage(&mut pdf, file_bytes, 601, 118),
            Err(super::HintStreamLoadError::Core(_))
        ));
    }

    #[test]
    fn check_reports_uncompressed_after_compressed_like_qpdf() {
        // flpdf-2osux: qpdf's linearization check warns when any xref stream
        // section has a type-1/type-0 entry after its first type-2 entry
        // (QPDF.cc:1070,1110-1116, QPDF_linearization.cc:474-481). This
        // fixture is flpdf's own `--linearize --object-streams=generate`
        // output with its part-2 xref stream's `/Index` subsections
        // reordered (objects 13-16, then 6-12) so the byte sequence a type-2
        // run before a type-1 run -- no object's own resolved value changes,
        // only the physical entry order within the section. Verified
        // byte-for-byte identical against /usr/bin/qpdf 11.9.0's own
        // `--check` output (four warnings, same order, same exit code).
        let file_bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/linearized-uncompressed-after-compressed.pdf"
        ));
        let mut pdf = Pdf::open(Cursor::new(file_bytes.to_vec())).expect("fixture should open");
        let warnings = check_linearization_warnings(&mut pdf, file_bytes, false)
            .into_result()
            .expect("the fixture is linearized enough to reach every soft-warning check");
        assert!(
            warnings.iter().any(|warning| warning
                == "linearized file contains an uncompressed object after a compressed one in a cross-reference stream"),
            "{warnings:?}"
        );
    }

    #[test]
    fn check_linearization_strict_mode_fails_on_uncompressed_after_compressed() {
        // The same fixture, through `check_linearization`'s strict
        // (collect_soft_warnings = false) entry point: this check's
        // `else { fail!(...) }` arm escalates the same qpdf warning to a hard
        // `InvalidParam` there. The fixture's /T value was corrected to match
        // (verified against qpdf 11.9.0: this is the first divergence the
        // strict walk reaches; /E's later, separate mismatch is not).
        let file_bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/linearized-uncompressed-after-compressed.pdf"
        ));
        let mut pdf = Pdf::open(Cursor::new(file_bytes.to_vec())).expect("fixture should open");
        let error = super::check_linearization(&mut pdf, file_bytes)
            .expect_err("the fixture's cross-reference stream entry order must fail strict mode");
        assert!(
            matches!(
                &error,
                LinearizationCheckError::InvalidParam { message }
                    if message == "linearized file contains an uncompressed object after a compressed one in a cross-reference stream"
            ),
            "{error:?}"
        );
    }

    #[test]
    fn is_linearized_accepts_a_real_linearized_marker() {
        let mut file_bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/linearized-one-page.pdf"
        ))
        .to_vec();
        let original_length = file_bytes.len();
        let old = format!("/Linearized 1 /L {original_length}");
        let new = format!("/Linearized 1.0 /L {}", original_length + 2);
        let offset = file_bytes
            .windows(old.len())
            .position(|window| window == old.as_bytes())
            .expect("fixture must contain its linearization marker");
        file_bytes.splice(offset..offset + old.len(), new.bytes());

        let mut pdf = Pdf::open(Cursor::new(file_bytes)).expect("fixture should open");
        assert!(pdf
            .is_linearized()
            .expect("real-valued /Linearized should be accepted"));
    }

    #[test]
    fn check_linearization_loads_the_four_item_overflow_hint_stream() {
        let file_bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/linearized-one-page.pdf"
        ));
        let bytes = super::add_overflow_hint_items_for_test(file_bytes.to_vec());

        super::check_linearization_bytes(&bytes)
            .expect("the checker should load and merge a four-item /H fixture");
    }

    #[test]
    fn check_linearization_keeps_raw_page_identity_through_hint_validation() {
        let file_bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/linearized-one-page.pdf"
        ));
        let mut pdf = Pdf::open(Cursor::new(file_bytes.to_vec())).expect("fixture should open");
        let catalog = pdf.root_handle().expect("fixture has a Catalog");
        let pages = catalog
            .try_get_key(b"/Pages")
            .expect("Catalog has a /Pages entry");
        let kids = pages.try_get_key(b"/Kids").expect("page tree has /Kids");
        let original_page = kids
            .try_get_array_item(0)
            .expect("page tree child resolves");
        let object_number = original_page.get_obj_gen().get_obj();
        original_page
            .try_dereference()
            .expect("first page resolves to its dictionary");
        let page_dictionary = original_page
            .as_dictionary()
            .expect("first page is a dictionary");

        let raw_page = pdf.get_object_handle_by_raw_identity(object_number, 65_535);
        raw_page.set_resolved(ObjectValue::Dictionary(page_dictionary));
        pages
            .replace_key(b"/Kids", ObjectHandle::array(vec![raw_page]))
            .expect("replace the first page with its raw-generation identity");

        let error = check_linearization_warnings(&mut pdf, file_bytes, false)
            .into_result()
            .expect_err("qpdf's missing raw xref row is a linearization warning");
        assert!(
            matches!(
                &error,
                LinearizationCheckError::Exc(error)
                    if error.get_message_detail()
                        == b"getLinearizationOffset called for xref entry not of type 1 or 2".as_slice()
            ),
            "expected qpdf's raw xref failure boundary; got {error:?}"
        );
    }

    #[test]
    fn check_linearization_warns_for_replaced_page_without_source_extent_like_qpdf() {
        let file_bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/linearized-one-page.pdf"
        ));
        let mut pdf = Pdf::open(Cursor::new(file_bytes.to_vec())).expect("fixture should open");
        let catalog = pdf.root_handle().expect("fixture has a Catalog");
        let pages = catalog
            .try_get_key(b"/Pages")
            .expect("Catalog has a /Pages entry");
        let kids = pages.try_get_key(b"/Kids").expect("page tree has /Kids");
        let page = kids
            .try_get_array_item(0)
            .expect("page tree child resolves");
        let page_ref = page
            .object_ref()
            .expect("fixture page has a valid reference");
        page.try_dereference()
            .expect("first page resolves to its dictionary");
        let page_dictionary = page.as_dictionary().expect("first page is a dictionary");
        pdf.replace_object(
            page_ref,
            ObjectHandle::dictionary(page_dictionary.into_iter().collect()),
        )
        .expect("replace the page as qpdf replaceObject does");

        let warnings = check_linearization_warnings(&mut pdf, file_bytes, false)
            .into_result()
            .expect("qpdf warns about hint lengths for an in-memory replaced page");
        assert_eq!(
            warnings,
            [
                "shared object 0 length mismatch: hint table = 189; computed = -720",
                "page length mismatch for page 0: hint table = 479; computed length = -430 (offset = 719)",
            ]
        );
    }

    #[test]
    fn compute_hint_data_keeps_objects_shared_by_later_pages_as_raw_identities() {
        fn page(resources: ObjectHandle) -> ObjectHandle {
            ObjectHandle::dictionary(vec![
                (b"/Type".to_vec(), ObjectHandle::name(b"Page".to_vec())),
                (
                    b"/MediaBox".to_vec(),
                    ObjectHandle::array(vec![
                        ObjectHandle::integer(0),
                        ObjectHandle::integer(0),
                        ObjectHandle::integer(612),
                        ObjectHandle::integer(792),
                    ]),
                ),
                (b"/Resources".to_vec(), resources),
            ])
        }

        let mut pdf = Pdf::empty().expect("empty PDF");
        let shared_resources = pdf
            .make_indirect_from_object_handle(ObjectHandle::dictionary(vec![]))
            .expect("install shared resources");
        let _pages = {
            let mut helper = PageDocumentHelper::new(&mut pdf);
            helper
                .add_page(
                    PageInput::target(page(ObjectHandle::dictionary(vec![]))),
                    false,
                )
                .expect("add first page with private resources");
            helper
                .add_page(PageInput::target(page(shared_resources.clone())), false)
                .expect("add second page with shared resources");
            helper
                .add_page(PageInput::target(page(shared_resources.clone())), false)
                .expect("add third page with shared resources");
            helper
                .get_all_pages()
                .expect("enumerate the three pages")
                .iter()
                .map(ObjectHandle::get_obj_gen)
                .collect::<Vec<_>>()
        };

        let computed =
            super::compute_hint_data(&mut pdf).expect("classify objects by raw page users");

        assert!(computed
            .part8_objects
            .contains(&shared_resources.get_obj_gen()));
    }
}
