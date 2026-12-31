//! `flpdf` is a pure-Rust toolkit for reading, inspecting, transforming, and writing PDF documents.
//!
//! qpdf correspondence: crate root aggregating multiple qpdf library components and flpdf-only APIs.
//!
//! The crate is organised as a few small layers that you can mix as needed:
//!
//! - [`Pdf`] is the parsed-but-lazy document handle. [`Pdf::open`] reads the trailer
//!   and cross-reference table, then resolves objects on demand via canonical ObjectHandle resolution.
//!   [`Pdf::uninitialized`] represents qpdf's default-constructed document before
//!   any input source has been processed.
//! - [`ObjectHandle`] and [`ObjectRef`] are the data model.
//! - [`pages`] and [`outline_object_helper`] are traversal helpers built on top of `Pdf`. They
//!   mirror the read-only inspection surface that `qpdf --show-pages` and
//!   `--json-key=outlines` provide.
//! - [`PdfWriter`] configures the one fresh full-rewrite output with qpdf-shaped
//!   settings.
//! - [`job::Job::check`] owns the qpdf-compatible document-check lifecycle and
//!   warning/exit-status boundary.
//! - [`crypto_provider::CryptoProvider`] selects the backend for hashing,
//!   encryption and random numbers. The pure-Rust `native` backend is always
//!   available (it also builds for WebAssembly); the `crypto-openssl` feature
//!   adds an `openssl` backend and makes it the default.
//!
//! # End-to-end example
//!
//! ```no_run
//! use std::fs::File;
//! use std::io::BufReader;
//! use flpdf::{PageDocumentHelper, Pdf, PdfWriter};
//!
//! let file = BufReader::new(File::open("input.pdf")?);
//! let mut pdf = Pdf::open(file)?;
//!
//! for page in PageDocumentHelper::new(&mut pdf).get_all_pages()? {
//!     let id = page.get_obj_gen();
//!     println!("page: {} {}", id.get_obj(), id.get_gen());
//! }
//!
//! let mut writer = PdfWriter::new(&mut pdf);
//! writer.set_output_file("output.pdf")?;
//! writer.write()?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Errors flow through the unified [`Error`] enum and the crate-level [`Result`] alias,
//! except for the small [`ParseObjectRefError`] returned by
//! [`ObjectRef::parse`].
//!
//! # Known limitations
//!
//! - **Outline and page-label preservation.** Support scope varies by
//!   operation:
//!
//!   - [`PdfWriter`] output (with no page selection) preserves both destination
//!     sources — the legacy catalog `/Dests` dictionary and the modern
//!     `/Names /Dests` name tree (ISO 32000-2 §7.9.6, §12.3.2.3); deeply
//!     nested outlines (walks are iterative); all five `/A` action subtypes
//!     (`GoTo`, `GoToR`, `URI`, `Launch`, `Named`) plus their `/Next`
//!     chains (ISO 32000-2 §12.6.2); the `/SE` structure-element link
//!     (ISO 32000-2 §14.7); and the `/PageLabels` number-tree ranges
//!     (ISO 32000-2 §7.9.7).
//!   - [`rebuild_page_tree`] alone only rewrites the `/Pages` tree; it
//!     does NOT remap outline `/Dest` refs, does NOT drop `/Dests`
//!     entries whose targets went away, and does NOT reconstruct
//!     `/PageLabels`. Serializing only `rebuild_page_tree`'s output
//!     leaves stale destinations and label ranges pointing at pages no
//!     longer in the tree. Pair it with
//!     [`job::remap_outline_and_dests`] and (when labels matter)
//!     [`PageLabelDocumentHelper::labels_for_selection`] +
//!     [`PageLabelDocumentHelper::write_reconstructed_labels`] — the
//!     [`extract_pages`] and [`merge_documents`] pipelines assemble
//!     that combination for you.
//!   - [`merge_documents`] preserves outlines, both dest sources, and the
//!     trailer `/Info` dictionary for the PRIMARY input only (matching qpdf
//!     `--pages`), and reconstructs `/PageLabels` across every input's
//!     selected pages.
//!   - [`extract_pages`] returns a new document whose serialized output is
//!     minimal and intentionally omits catalog-level navigation — `/Outlines`,
//!     catalog `/Dests`, and `/Names /Dests` are all dropped — as well as the
//!     source's trailer `/Info`, because it builds on an empty document and
//!     copies pages rather than document-level data (matching qpdf
//!     `--empty --pages`). Only `/PageLabels` is reconstructed for the
//!     selection. Callers who need outlines, dests, or `/Info` preserved
//!     should use [`merge_documents`] with a single input.
//! - **Raw outline keys are preserved.** Ordinary rewriting keeps `/SE`,
//!   `/Dest`, `/A`, and unknown outline dictionary keys as PDF objects rather
//!   than applying flpdf-specific validation or pruning policy.
//! - **`flpdf --json`'s `pagelabels` section** uses qpdf JSON v2's outer
//!   `{index, label}` entries and raw page-label dictionaries (`/S`, `/P`,
//!   `/St`). The `outlines` section uses qpdf JSON v2's key layout.
//! - **JPEGs with five to ten components need a patched decoder.** qpdf decodes
//!   `/DCTDecode` data with up to ten components. Builds from crates.io link
//!   the published `libjpeg-turbo-rs` crate, which stops at four, so decoding
//!   such an image fails there. Builds from the flpdf repository carry a
//!   patched decoder and accept ten. Grayscale, RGB, and CMYK JPEGs are not
//!   affected. The `qpdf-libjpeg-compat` feature, which links the system
//!   libjpeg, lifts the limit for crates.io builds.

// Mechanically enforce threat-model guarantee (a): no undefined behaviour.
// The explicit system-libjpeg compatibility backend lives in the optional
// flpdf-libjpeg-compat crate; this crate keeps unsafe code denied.
#![deny(unsafe_code)]

#[cfg(test)]
mod test_catalog;
#[cfg(test)]
extern crate self as flpdf;

pub mod acroform_document_helper;
pub mod annotation_object_helper;
pub(crate) mod bit_stream;
pub(crate) mod bit_writer;
pub mod content_normalizer;
pub mod content_stream;
pub mod crypto_impl;
mod crypto_native;
#[cfg(feature = "crypto-openssl")]
mod crypto_openssl;
pub mod crypto_provider;
pub mod default_appearance;
pub mod diagnostics;
pub mod document_json;
pub mod embedded_files;
pub mod encryption;
pub mod engine;
pub mod error;
pub mod filespec_helper;
pub mod form_field_object_helper;
pub mod global;
pub(crate) mod input_source;
pub mod job;
pub mod json;
pub mod json_inspect;
pub mod linearization;
pub mod logger;
pub mod matrix;
pub(crate) mod md5;
#[allow(unsafe_code)]
mod memory_usage;
mod nntree;
pub mod object_copy;
mod object_handle;
pub mod object_ref;
pub mod objr_obj_annot_p;
pub(crate) mod optimization;
pub mod outline_document_helper;
pub mod outline_object_helper;
pub(crate) mod overlay_appearance_stream;
mod page_annotation_flatten;
pub mod page_document_helper;
pub mod page_extract;
pub(crate) mod page_form_xobject;
pub mod page_label_document_helper;
pub mod page_object_helper;
pub mod page_splice;
pub mod pages;
pub mod parser;
pub mod pdf;
pub mod pdf_string;
mod pdf_syntax;
pub mod pdf_version;
pub mod pipeline;
pub mod qdf_fix;
pub(crate) mod qpdf_obj_gen;
mod qpdf_time;
pub mod qutil;
pub mod reader;
mod resource_finder;
mod resource_replacer;
pub mod resources;
pub mod signatures;
pub mod stream_filter;
pub mod struct_tree_pg;
pub mod thread_bead_p;
pub mod token_filter;
pub mod tokenizer;
pub mod writer;
pub mod xref;
pub mod xref_entry;

pub use logger::Logger;

pub use acroform_document_helper::{AcroFormDocumentHelper, AcroFormFieldInfo};
pub use annotation_object_helper::AnnotationObjectHelper;
pub use content_normalizer::{normalize_content_stream, ContentNormalization};
pub use content_stream::ObjectHandleParserCallbacks as ObjectParserCallbacks;
pub use content_stream::{parse_content_operations, ObjectHandleParserCallbacks, ParseControl};
pub use default_appearance::{parse_default_appearance, DefaultAppearance, TextColor};
pub use diagnostics::Diagnostics;
pub use embedded_files::{
    delete_embedded_file, insert_embedded_file, list_embedded_files,
    list_embedded_files_with_max_depth, remove_attachment, EmbeddedFileDocumentHelper,
    DEFAULT_MAX_EMBEDDED_FILES_DEPTH,
};
pub use encryption::permissions::{
    Permissions, PermissionsConfig, PrintPermission, R2PermissionsConfig,
};
pub use encryption::{
    CopyEncryptionSource, EncryptMethod, EncryptParams, ObjectKeyAlg, PasswordMode,
    PasswordWriteNotice,
};
pub use error::{EncryptedError, Error, ErrorCode, Exc, Result, UsageError};
pub use filespec_helper::{
    encode_utf16be, format_pdf_date, md5_checksum, EmbeddedFileStream, FileParamDates, FileSpec,
    FileSpecBuilder,
};
pub use form_field_object_helper::FormFieldObjectHelper;
#[allow(deprecated)]
pub use job::{
    add_attachment_from_path, ascii_filename_fallback, copy_duplicate_page_annotations,
    extract_attachment, extract_attachment_to_path, handle_under_overlay, merge_documents,
    overlay_verbose_report, write_attachment, MergeInput, OverlayKind, OverlaySpec,
    OverlayVerbosePage, OverlayVerboseSource, PageRange, DEFAULT_MAX_ACROFORM_DEPTH,
};
pub use job::{optimize_images, ImageOptimizationOptions, RemoveUnreferencedResources};
pub use matrix::{Matrix, Rectangle};
pub use nntree::{
    NameTree, NameTreeCursor, NumberTree, NumberTreeCursor, DEFAULT_MAX_TREE_DEPTH, LEAF_MAX,
};
pub use object_handle::{
    ArrayItemCursor, ArrayItems, DictItem, DictItemCursor, DictItems, JsonStreamData, ObjectHandle,
    ObjectHandleMatrix, ObjectJsonError, StreamDataProvider, STREAM_ENCODE_COMPRESS,
    STREAM_ENCODE_NORMALIZE,
};
pub use object_ref::{ObjectRef, ParseObjectRefError};
pub use objr_obj_annot_p::drop_objr_obj_annot_dangling_p;
pub use outline_document_helper::OutlineDocumentHelper;
pub use outline_object_helper::{OutlineId, OutlineItem, OutlineTree, OutlineTreeIter};
pub use page_document_helper::{PageDocumentHelper, PageInput};
pub use page_extract::{extract_page, extract_pages};
pub use page_label_document_helper::{LabelRange, LabelStyle, PageLabelDocumentHelper};
pub use page_object_helper::PageObjectHelper;
pub use page_splice::{splice_pages, splice_pages_with_max_depth};
pub use pages::tree_rebuild::{rebuild_page_tree, rebuild_page_tree_with_max_depth, RebuildResult};
pub use pdf::Pdf;
pub use pdf_version::{parse_pdf_version, parse_pdf_version_spec, PdfVersion};
pub use pipeline::{
    Pipeline, PipelineError, PipelineHandle, PipelineRef, PipelineResult, PipelineShl,
};
pub use qdf_fix::{fix_qdf, fix_qdf_to};
pub use qpdf_obj_gen::ObjGen;
pub use reader::{PdfOpenOptions, ReadSeek};
pub use signatures::{
    acroform_sig_flags, clear_sig_flags, signatures, signatures_with_max_depth,
    strip_signature_values, SignatureInfo, DEFAULT_MAX_SIGNATURE_FIELD_DEPTH,
    SIG_FLAGS_APPEND_ONLY, SIG_FLAGS_SIGNATURES_EXIST,
};
pub use stream_filter::{register_stream_filter, OwnedDecodePipeline, StreamFilter};
pub use struct_tree_pg::{
    drop_struct_elem_dangling_pg, drop_struct_elem_dangling_pg_with_max_depth,
    DEFAULT_MAX_STRUCT_TREE_DEPTH,
};
pub use thread_bead_p::drop_thread_bead_dangling_p;
pub use token_filter::{TokenFilter, TokenFilterOutput};
pub use tokenizer::{Token as ContentToken, TokenType as ContentTokenType};
#[cfg(any(test, feature = "qpdf-zlib-compat"))]
#[doc(hidden)]
pub use writer::V5Randomness;
pub use writer::{
    write_stream_to_buf, CompressStreams, DecodeLevel, NewlineBeforeEndstream, ObjectStreamMode,
    PdfWriter, StreamDataMode, WriterConfiguration,
};
pub use xref::XrefForm;
pub use xref_entry::XrefEntry;

/// Crate version, mirroring `Cargo.toml`'s `[package].version`.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Return the pinned qpdf library version exposed by qpdf's
/// `QPDF::QPDFVersion` (`libqpdf/QPDF.cc:178-181`). This is deliberately
/// separate from [`version`], which reports flpdf's Cargo package version.
/// qpdf-shaped CLI and helper-process output must use this value.
pub fn qpdf_version() -> &'static str {
    "11.9.0"
}
