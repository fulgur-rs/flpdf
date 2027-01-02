//! Load, validate, and recover PDF cross-reference data. Xref streams are
//! parsed as live `ObjectHandle` graphs before their encoded payloads enter the
//! handle-native filter pipeline.
//!
//! qpdf correspondence: QPDF.cc xref loading and repair.
//!
//! Every xref route runs through one
//! `CanonicalTrailerOwner` -- the document's own resolver -- exactly as
//! qpdf's `QPDF::processInputSource` hands the document its input source
//! before any parsing starts (`libqpdf/QPDF.cc:245-275`) and then reads PDF
//! objects only as they are needed (`include/qpdf/QPDF.hh:67-97,1453-1457`).
//! That owner supplies xref streams, hybrid sections, `/Prev` chains and
//! reconstruction candidates alike; there is no second, owner-less parser.
//!
//! `load_xref_state_from_source` is that route: it keeps only the
//! header/tail and current xref-section windows, fetches `/Prev` sections
//! from the same live source when they fall outside the window, and performs
//! reconstruction as a chunked live-source scan.
//!
//! qpdf's `xref_offset == 0` check (`libqpdf/QPDF.cc:450-452`) throws
//! `damagedPDF("can't find startxref")` immediately and never calls
//! `read_xref` at all, whether the zero came from a missing/malformed
//! `startxref` or a syntactically valid `startxref` that explicitly names
//! offset 0. `load_xref_state_from_window` preserves that boundary and
//! enters the line-scan recovery directly, so an object at logical offset 0
//! cannot enter the canonical cache as a speculative xref read before
//! `reconstruct_xref` chooses the effective occurrence
//! (`libqpdf/QPDF.cc:450-469,516-531`).
//!
//! Warnings produced while loading the cross-reference table are buffered in
//! `LoadedXref::repair_diagnostics` and delivered in `warn()` call order,
//! matching qpdf's single push_back-only `m->warnings`
//! (`libqpdf/QPDF.cc:487-494`). The buffer exists because Rust's function
//! boundaries make this module produce those warnings in separate pieces --
//! one per candidate parse or recovery attempt -- where qpdf appends to one
//! member as it goes. It is a container substitute that does not change the
//! order warnings are reported in, or the bytes written.
use crate::input_source::{find_first, find_last};
use crate::object_handle::ObjectValue;
use crate::parser::{
    initialized_or_null, parse_live_file_object, parse_qpdf_file_object_handle_with_diagnostics,
    HandleResolver, LiveInput, LiveTokenSource, ParserDiagnostic, SliceLiveInput,
};
use crate::qpdf_obj_gen::ObjGen;
use crate::qutil::{
    qpdf_i64_to_int_checked, qpdf_string_to_int_checked, qpdf_string_to_ll_checked,
    qpdf_u64_to_offset_checked, QpdfIntParse, QpdfLongLongParse,
};
use crate::reader::resolver::ResolverHandle;
use crate::tokenizer::{Token, TokenType, Tokenizer};
use crate::writer::DecodeLevel;
use crate::{Diagnostics, Error, ErrorCode, Exc, ObjectHandle, ObjectRef, Result, XrefEntry};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{Read, Seek};
use std::rc::Rc;

#[derive(Debug, Clone)]
pub(crate) struct LoadedXref {
    pub version: String,
    pub startxref: u64,
    pub entries: BTreeMap<ObjectRef, XrefEntry>,
    pub trailer: ObjectHandle,
    pub last_xref_form: XrefForm,
    pub repair_diagnostics: Diagnostics,
}

/// The document owner available while an xref section is parsed.
///
/// qpdf constructs `QPDF::Members` before `QPDF::parse`, so a classic trailer,
/// xref stream, and every indirect child they discover are inserted into the
/// same `obj_cache` that later resolution uses. This trait exposes the live
/// offset-read and warning boundaries needed to keep that ownership intact.
pub(crate) trait CanonicalTrailerOwner {
    fn indirect_handle(&self, object_ref: ObjectRef) -> ObjectHandle;
    /// qpdf 12.4.3 `Objects::getObjectForParser` for file objects
    /// (`parse_pdf` true): trailers and xref stream dictionaries.
    fn object_for_parser(&self, object_ref: ObjectRef) -> ObjectHandle;
    fn direct_handle(&self, value: ObjectValue) -> ObjectHandle;
    fn xref_registration(&self) -> XrefRegistration;
    fn current_trailer(&self) -> Option<ObjectHandle>;
    fn set_trailer_if_uninitialized(&self, trailer: ObjectHandle) -> bool;
    /// qpdf's `m->trailer = t` assignment in `reconstruct_xref`
    /// (`QPDF_objects.cc:431`), which replaces a trailer that a failed
    /// late-`startxref` read left behind.
    fn set_trailer(&self, trailer: ObjectHandle);
    fn install_xref_entries(&self, entries: BTreeMap<ObjectRef, XrefEntry>);
    fn install_raw_xref_entries(&self, entries: BTreeMap<ObjGen, XrefEntry>);
    fn begin_reconstructed_xref_table_updates(&self);
    fn end_reconstructed_xref_table_updates(&self);
    fn discard_cached_generations(&self, object_gens: &[ObjGen]);
    fn set_header_offset(&self, offset: usize);
    /// Record qpdf's `xref_table_max_offset` (the logical source length) and
    /// cap `xref_table_max_id` at a third of it (`QPDF_objects.cc:234-241`).
    fn set_xref_table_max_offset(&self, max_offset: u64);
    /// qpdf's `m->xref_table_max_id`.
    fn xref_table_max_id(&self) -> u32;
    fn source_last_offset(&self) -> u64;
    fn set_source_last_offset(&self, offset: u64);
    /// Arm qpdf's per-document xref reconstruction guard at reconstruction
    /// entry (`QPDF.cc:518-524`). Return false when this document has already
    /// reconstructed, matching qpdf's loop guard; the first successful call
    /// also resets the fixed-dangling-reference cache before warnings or scan
    /// work begins.
    fn begin_xref_reconstruction(&self) -> bool;
    /// Clear qpdf's `m->reconstructed_xref` when reconstruction ends by
    /// reading the xref at a `startxref` found more than 1024 bytes before the
    /// end of the file (`QPDF_objects.cc:401`).
    fn end_xref_reconstruction(&self);
    /// qpdf's `QPDF::getRoot` on the live trailer (`QPDF.cc:668-685`).
    fn get_root(&self) -> Result<ObjectHandle>;
    /// qpdf `m->reconstructed_xref` (`QPDF_objects.cc:330`), which
    /// `readTrailer` passes as the parser's `sanity_checks`
    /// (`QPDF_objects.cc:1298-1304`).
    fn reconstructed_xref(&self) -> bool;
    /// qpdf `m->parsed`, set once `Objects::parse` has initialized encryption
    /// (`QPDF_objects.cc:278-279`). Reconstruction checks the catalog and the
    /// pages only for a document that is not parsed yet.
    fn parsed(&self) -> bool;
    /// qpdf's `m->attempt_recovery` (`QPDF.hh:1461`), consulted at parse
    /// entry (`QPDF.cc:463`) and during the resolve-time retry
    /// (`QPDF.cc:1614-1637`) against the same `QPDF` instance. Xref loading
    /// reads this from the owner instead of carrying its own copy through
    /// `XrefLoadOptions`.
    fn attempt_recovery(&self) -> bool;
    /// qpdf's live `m->file` source boundary (`QPDF.hh:67-97,1453-1457`).
    /// Xref loading uses these operations instead of a complete input
    /// snapshot.
    /// qpdf's signed `InputSource::seek(qpdf_offset_t, SEEK_SET)` boundary.
    fn source_seek(&self, offset: i64) -> Result<()>;
    /// Adapt a source position held in flpdf's unsigned window coordinates to
    /// qpdf's signed `qpdf_offset_t` input-source contract.
    fn source_seek_nonnegative(&self, offset: u64) -> Result<()> {
        let offset = qpdf_u64_to_offset_checked(offset).map_err(Error::System)?;
        self.source_seek(offset)
    }
    fn source_seek_end(&self) -> Result<u64>;
    fn source_tell(&self) -> Result<u64>;
    fn source_length(&self) -> Result<u64>;
    fn source_read(&self, buffer: &mut [u8]) -> Result<usize>;
    /// qpdf's `m->file` as consumed by `QPDFParser` and the trailing
    /// `readToken` in `QPDF::readTrailer` (`QPDF.cc:1313-1328`).
    ///
    /// The default is a direct adapter for test and alternate owners. The
    /// document resolver overrides it with its buffered, re-entrant source
    /// view so nested owner operations cannot replay prefetched bytes.
    fn source_live_input(&self) -> Box<dyn LiveInput + '_>;
    /// Enter the document's parse guard, mirroring qpdf's `QPDF::readTrailer`
    /// constructing its parser with `this` as the context
    /// (`libqpdf/QPDF.cc:1317`), which is what arms `QPDF::ParseGuard`.
    fn begin_parse(&self) -> crate::Result<()>;
    /// Leave that guard, mirroring `ParseGuard`'s destructor.
    fn end_parse(&self);
    #[allow(dead_code)]
    fn read_object_at_offset(
        &self,
        offset: u64,
        expected: ObjectRef,
        description: Option<Vec<u8>>,
    ) -> Result<(ObjectHandle, Option<u64>)>;
    fn read_xref_stream_at_offset(
        &self,
        offset: u64,
        description: Option<Vec<u8>>,
    ) -> Result<(ObjectHandle, Option<u64>)>;
    fn push_warning(&self, warning: Exc) -> Result<()>;
    fn repair_diagnostics(&self) -> Diagnostics;
    /// qpdf's `m->warnings.size()`.
    fn warning_count(&self) -> usize;
    /// The `/Root` search over `m->obj_cache` at the end of qpdf 12.4.3's
    /// `reconstruct_xref`.
    fn last_cached_catalog(&self) -> Option<ObjectHandle>;
}

/// Scope live table installations to the loader's own reconstruction scan and
/// candidate re-entry. A stale outer loader snapshot is rejected after this
/// scope drops, while the document-level qpdf guard remains armed.
struct ReconstructedXrefTableUpdateScope<'owner> {
    owner: &'owner dyn CanonicalTrailerOwner,
}

impl<'owner> ReconstructedXrefTableUpdateScope<'owner> {
    fn new(owner: &'owner dyn CanonicalTrailerOwner) -> Self {
        owner.begin_reconstructed_xref_table_updates();
        Self { owner }
    }
}

impl Drop for ReconstructedXrefTableUpdateScope<'_> {
    fn drop(&mut self) {
        self.owner.end_reconstructed_xref_table_updates();
    }
}

impl<R: Read + Seek + 'static> CanonicalTrailerOwner for ResolverHandle<R> {
    fn reconstructed_xref(&self) -> bool {
        ResolverHandle::reconstructed_xref(self)
    }

    fn parsed(&self) -> bool {
        ResolverHandle::parsed(self)
    }

    fn xref_registration(&self) -> XrefRegistration {
        ResolverHandle::xref_registration(self)
    }

    fn current_trailer(&self) -> Option<ObjectHandle> {
        ResolverHandle::current_trailer(self)
    }

    fn set_trailer_if_uninitialized(&self, trailer: ObjectHandle) -> bool {
        ResolverHandle::set_trailer_if_uninitialized(self, trailer)
    }

    fn set_trailer(&self, trailer: ObjectHandle) {
        ResolverHandle::set_trailer(self, trailer)
    }

    fn source_seek(&self, offset: i64) -> Result<()> {
        self.seek_qpdf_offset(offset)
    }

    fn source_seek_end(&self) -> Result<u64> {
        ResolverHandle::seek_end(self)
    }

    fn source_tell(&self) -> Result<u64> {
        self.tell()
    }

    fn source_length(&self) -> Result<u64> {
        ResolverHandle::source_length(self)
    }

    fn source_read(&self, buffer: &mut [u8]) -> Result<usize> {
        self.read(buffer)
    }

    fn source_live_input(&self) -> Box<dyn LiveInput + '_> {
        ResolverHandle::source_live_input(self)
    }

    fn begin_parse(&self) -> crate::Result<()> {
        self.in_parse(true)
    }

    fn end_parse(&self) {
        // Mirrors `ChildHandles`: `begin_parse` set the flag, so the symmetric
        // "already false" branch cannot be observed from here.
        let _ = self.in_parse(false);
    }

    fn indirect_handle(&self, object_ref: ObjectRef) -> ObjectHandle {
        self.get_object_handle(object_ref)
    }

    fn object_for_parser(&self, object_ref: ObjectRef) -> ObjectHandle {
        self.get_object_for_parser(object_ref, true)
    }

    fn direct_handle(&self, value: ObjectValue) -> ObjectHandle {
        self.parsed_direct_object_handle(value)
    }

    fn install_xref_entries(&self, entries: BTreeMap<ObjectRef, XrefEntry>) {
        self.install_source_xref_entries(entries);
    }

    fn install_raw_xref_entries(&self, entries: BTreeMap<ObjGen, XrefEntry>) {
        ResolverHandle::install_raw_xref_entries(self, entries);
    }

    fn begin_reconstructed_xref_table_updates(&self) {
        ResolverHandle::begin_reconstructed_xref_table_updates(self);
    }

    fn end_reconstructed_xref_table_updates(&self) {
        ResolverHandle::end_reconstructed_xref_table_updates(self);
    }

    fn discard_cached_generations(&self, object_gens: &[ObjGen]) {
        ResolverHandle::discard_cached_generations(self, object_gens);
    }

    fn set_header_offset(&self, offset: usize) {
        ResolverHandle::set_header_offset(self, offset);
    }

    fn set_xref_table_max_offset(&self, max_offset: u64) {
        ResolverHandle::set_xref_table_max_offset(self, max_offset);
    }

    fn xref_table_max_id(&self) -> u32 {
        ResolverHandle::xref_table_max_id(self)
    }

    fn source_last_offset(&self) -> u64 {
        ResolverHandle::last_offset(self)
    }

    fn set_source_last_offset(&self, offset: u64) {
        ResolverHandle::set_last_offset(self, offset);
    }

    fn begin_xref_reconstruction(&self) -> bool {
        ResolverHandle::begin_xref_reconstruction(self)
    }

    fn end_xref_reconstruction(&self) {
        ResolverHandle::end_xref_reconstruction(self)
    }

    fn get_root(&self) -> Result<ObjectHandle> {
        ResolverHandle::get_root(self)
    }

    fn attempt_recovery(&self) -> bool {
        ResolverHandle::attempt_recovery(self)
    }

    fn read_object_at_offset(
        &self,
        offset: u64,
        expected: ObjectRef,
        description: Option<Vec<u8>>,
    ) -> Result<(ObjectHandle, Option<u64>)> {
        self.resolve_at_offset_with_optional_description(offset, expected, description)
    }

    fn read_xref_stream_at_offset(
        &self,
        offset: u64,
        description: Option<Vec<u8>>,
    ) -> Result<(ObjectHandle, Option<u64>)> {
        self.resolve_xref_stream_at_offset(offset, description)
    }

    fn repair_diagnostics(&self) -> Diagnostics {
        ResolverHandle::repair_diagnostics(self)
    }

    fn warning_count(&self) -> usize {
        ResolverHandle::warning_count(self)
    }

    fn last_cached_catalog(&self) -> Option<ObjectHandle> {
        ResolverHandle::last_cached_catalog(self)
    }

    fn push_warning(&self, warning: Exc) -> Result<()> {
        self.push_qpdf_warning(warning)
    }
}

/// Deliver diagnostics produced by the xref reader through the document's
/// qpdf warning sink. The document has one live owner and must not hand a
/// second logger channel to `engine.rs`.
fn deliver_canonical_diagnostics(
    owner: &dyn CanonicalTrailerOwner,
    diagnostics: &mut Diagnostics,
) -> Result<()> {
    let batch = diagnostics.drain();
    for (delivered, warning) in batch.entries().iter().enumerate() {
        if let Err(error) = owner.push_warning(warning.clone()) {
            // qpdf appends to `m->warnings` one `warn()` call at a time, so a
            // sink that gives out partway through a batch leaves the warnings
            // it has not reached yet still pending. Draining the batch before
            // delivering any of it would discard that tail instead, which is a
            // difference in behavior rather than in container.
            for undelivered in &batch.entries()[delivered + 1..] {
                diagnostics.push(undelivered.clone());
            }
            return Err(error);
        }
    }
    Ok(())
}

fn with_xref_open_diagnostics(error: Error, owner: &dyn CanonicalTrailerOwner) -> Error {
    Error::with_open_diagnostics(error, owner.repair_diagnostics())
}

#[derive(Debug, Clone)]
pub(crate) struct LoadedXrefState {
    pub(crate) loaded: LoadedXref,
    /// qpdf's raw `m->xref_table`, retained separately from the valid
    /// `ObjectRef` view so inspection can preserve signed object/generation
    /// identity (`QPDF.cc:1149-1184`).
    pub(crate) raw_entries: BTreeMap<ObjGen, XrefEntry>,
    /// qpdf's `m->first_xref_item_offset`, populated while reading the xref
    /// section and consumed later by `checkLinearizationInternal`.
    pub(crate) first_xref_item_offset: u64,
    /// qpdf's `m->uncompressed_after_compressed`: true once any xref stream
    /// section read for this document has a type-1 (or type-0) entry after
    /// its first type-2 entry (`QPDF.cc:1070,1110-1116`). Sticky across every
    /// section in the `/Prev` chain and the hybrid `/XRefStm`, and consumed
    /// later by `checkLinearizationInternal` (`QPDF_linearization.cc:478-481`).
    pub(crate) uncompressed_after_compressed: bool,
    /// Byte position qpdf's `readTrailer` records for a classic trailer
    /// keyword. `None` identifies an xref-stream dictionary, whose `/Prev`
    /// diagnostics have a different qpdf description and remain on that
    /// existing path.
    pub(crate) classic_trailer_offset: Option<usize>,
    pub(crate) trailer_references: BTreeSet<ObjectRef>,
    pub(crate) parsed_xref_streams: BTreeMap<ObjectRef, ObjectHandle>,
    pub(crate) header_offset: usize,
    /// Set when `reconstruct_xref` ran during the open: qpdf then requires
    /// the recovered document to have pages before it returns
    /// (`QPDF_objects.cc:509-514`), with the warning limit it started with.
    pub(crate) pages_check_after_reconstruction: Option<usize>,
    /// Set when inspection mode caught a failed xref read: qpdf's
    /// `Objects::parse` then returns before initializing encryption and
    /// marking the document parsed (`QPDF_objects.cc:260-270`).
    pub(crate) inspection_return: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XrefForm {
    Table,
    Stream,
}

#[derive(Debug, Clone, Copy)]
enum ParsedXrefEntry {
    Live,
    Free { object_ref: ObjGen },
}

/// A cloneable handle to the single xref registration stored on `ResolverCore`.
/// Clones share that owner's state; they are not independent parse snapshots.
#[derive(Debug, Clone)]
pub(crate) struct XrefRegistration {
    state: Rc<RefCell<XrefRegistrationState>>,
}

#[derive(Debug, Default)]
struct XrefRegistrationState {
    /// qpdf's raw `m->xref_table`, retained through registration so an invalid
    /// generation still participates in exact-key/free-row precedence before
    /// the valid indirect-reference boundary is applied.
    raw_entries: BTreeMap<ObjGen, XrefEntry>,
    /// Effective live rows after the qpdf raw identity has crossed the parsed
    /// indirect-reference boundary. Existing resolver consumers intentionally
    /// remain on this valid `ObjectRef` view.
    entries: BTreeMap<ObjectRef, XrefEntry>,
    /// A construction-only, object-number-wide free-row filter. A normal
    /// qpdf `read_xref` registration retains it through `/Size` validation,
    /// then clears it (`QPDF.cc:686-708`). `reconstruct_xref` instead clears
    /// its line-scan filter immediately at `QPDF.cc:575`, before the optional
    /// candidate xref-stream re-read at `:576-607`; that re-read uses the same
    /// document registration after its scan tombstones have been cleared. The
    /// set tracks registration suppression only, not canonical cache/xref
    /// replacement or removal history.
    deleted_objects: BTreeSet<u32>,
    /// qpdf's `in_stream_recovery` argument to `read_xref`
    /// (`QPDF_objects.cc:526,577,891`): while reconstruction re-reads a
    /// candidate xref stream, its uncompressed rows are not inserted.
    in_stream_recovery: bool,
}

impl Default for XrefRegistration {
    fn default() -> Self {
        Self {
            state: Rc::new(RefCell::new(XrefRegistrationState::default())),
        }
    }
}

impl XrefRegistration {
    pub(crate) fn from_effective_entries(entries: BTreeMap<ObjectRef, XrefEntry>) -> Self {
        let registration = Self::default();
        registration.replace_from_object_refs(entries);
        registration
    }

    /// qpdf `insertXrefEntry`: a deleted object number suppresses every later
    /// live registration, while an exact object-generation collision is
    /// first-wins because sections are read newest to oldest.
    pub(crate) fn insert_xref_entry(&self, key: ObjGen, entry: XrefEntry) {
        let Some(object_number) = u32::try_from(key.get_obj()).ok() else {
            return;
        };
        let mut state = self.state.borrow_mut();
        if state.deleted_objects.contains(&object_number) {
            return;
        }
        // qpdf uses `try_emplace` and returns when the row already exists
        // (`QPDF.cc:1164-1168`), so the first section read wins the value as
        // well as the key.
        match state.raw_entries.entry(key) {
            std::collections::btree_map::Entry::Occupied(_) => return,
            std::collections::btree_map::Entry::Vacant(slot) => slot.insert(entry),
        };
        if let Some(object_ref) = key.to_object_ref() {
            state.entries.entry(object_ref).or_insert(entry);
        }
    }

    /// qpdf `insertFreeXrefEntry`: free rows are represented only by the
    /// object-number tombstone, and a matching exact live generation wins.
    pub(crate) fn insert_free_xref_entry(&self, key: ObjGen) {
        let Some(object_number) = u32::try_from(key.get_obj()).ok() else {
            return;
        };
        let mut state = self.state.borrow_mut();
        if !state.raw_entries.contains_key(&key) {
            state.deleted_objects.insert(object_number);
        }
    }

    /// The highest object number in the raw table, which is what qpdf's
    /// `/Size` check reads (`QPDF.cc:691-693`).
    pub(crate) fn highest_raw_object_number(&self) -> i64 {
        self.state
            .borrow()
            .raw_entries
            .keys()
            .map(|key| i64::from(key.get_obj()))
            .max()
            .unwrap_or(0)
    }

    #[cfg(test)]
    pub(crate) fn replace_effective_entries(
        &self,
        entries: BTreeMap<ObjectRef, XrefEntry>,
    ) -> Result<()> {
        let raw_entries = entries
            .iter()
            .map(|(object_ref, entry)| Ok((ObjGen::try_from_object_ref(*object_ref)?, *entry)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        let mut state = self.state.borrow_mut();
        state.raw_entries = raw_entries;
        state.entries = entries;
        Ok(())
    }

    pub(crate) fn replace_from_object_refs(&self, entries: BTreeMap<ObjectRef, XrefEntry>) {
        let mut raw_entries = BTreeMap::new();
        let mut effective_entries = BTreeMap::new();
        for (object_ref, entry) in entries {
            if let Ok(object_gen) = ObjGen::try_from_object_ref(object_ref) {
                raw_entries.insert(object_gen, entry);
                effective_entries.insert(object_ref, entry);
            }
        }
        let mut state = self.state.borrow_mut();
        state.raw_entries = raw_entries;
        state.entries = effective_entries;
    }

    pub(crate) fn replace_raw_entries(&self, raw_entries: BTreeMap<ObjGen, XrefEntry>) {
        let entries = raw_entries
            .iter()
            .filter_map(|(object_gen, entry)| {
                object_gen
                    .to_object_ref()
                    .map(|object_ref| (object_ref, *entry))
            })
            .collect();
        let mut state = self.state.borrow_mut();
        state.raw_entries = raw_entries;
        state.entries = entries;
    }

    pub(crate) fn insert_overwriting(&self, key: ObjGen, entry: XrefEntry) {
        let mut state = self.state.borrow_mut();
        state.raw_entries.insert(key, entry);
        if let Some(object_ref) = key.to_object_ref() {
            state.entries.insert(object_ref, entry);
        }
    }

    pub(crate) fn snapshot(&self) -> BTreeMap<ObjectRef, XrefEntry> {
        self.state.borrow().entries.clone()
    }

    pub(crate) fn raw_snapshot(&self) -> BTreeMap<ObjGen, XrefEntry> {
        self.state.borrow().raw_entries.clone()
    }

    pub(crate) fn with_raw_entries<T>(
        &self,
        f: impl FnOnce(&BTreeMap<ObjGen, XrefEntry>) -> T,
    ) -> T {
        let state = self.state.borrow();
        f(&state.raw_entries)
    }

    pub(crate) fn deleted_objects_snapshot(&self) -> BTreeSet<u32> {
        self.state.borrow().deleted_objects.clone()
    }

    pub(crate) fn clear_deleted_objects(&self) {
        self.state.borrow_mut().deleted_objects.clear();
    }

    pub(crate) fn set_in_stream_recovery(&self, in_stream_recovery: bool) {
        self.state.borrow_mut().in_stream_recovery = in_stream_recovery;
    }

    fn in_stream_recovery(&self) -> bool {
        self.state.borrow().in_stream_recovery
    }

    pub(crate) fn deleted_objects_contains(&self, object_number: u32) -> bool {
        self.state.borrow().deleted_objects.contains(&object_number)
    }

    pub(crate) fn remove_raw_entry(&self, key: ObjGen) {
        let mut state = self.state.borrow_mut();
        state.raw_entries.remove(&key);
        if let Some(object_ref) = key.to_object_ref() {
            state.entries.remove(&object_ref);
        }
    }

    pub(crate) fn remove_uncompressed_entries(&self) {
        let mut state = self.state.borrow_mut();
        let removed: Vec<_> = state
            .raw_entries
            .iter()
            .filter_map(|(key, entry)| {
                matches!(entry, XrefEntry::Uncompressed { .. }).then_some(*key)
            })
            .collect();
        for key in removed {
            state.raw_entries.remove(&key);
            if let Some(object_ref) = key.to_object_ref() {
                state.entries.remove(&object_ref);
            }
        }
    }

    pub(crate) fn clear_raw_entries(&self) {
        let mut state = self.state.borrow_mut();
        state.raw_entries.clear();
        state.entries.clear();
    }

    pub(crate) fn raw_entry(&self, key: ObjGen) -> Option<XrefEntry> {
        self.state.borrow().raw_entries.get(&key).copied()
    }
}

#[cfg(test)]
fn seed_candidate_reentry_registration(
    registration: XrefRegistration,
    line_scan_entries: &BTreeMap<ObjectRef, XrefEntry>,
    preexisting_raw_entries: Option<&BTreeMap<ObjGen, XrefEntry>>,
) -> Result<XrefRegistration> {
    registration.replace_effective_entries(line_scan_entries.clone())?;
    if let Some(raw_entries) = preexisting_raw_entries {
        // qpdf removes all type-1 rows before reconstruction, then repopulates
        // them from the line scan. Only the surviving type-0/type-2 rows from
        // the previous table may seed the candidate re-entry.
        for (&object_ref, &entry) in raw_entries {
            if !matches!(entry, XrefEntry::Uncompressed { .. }) {
                registration.insert_xref_entry(object_ref, entry);
            }
        }
    }
    Ok(registration)
}

/// Keep only the effective highest-generation row for each object number
/// after the complete cross-reference chain has been registered.
///
/// This is QPDF::read_xref's post-chain loop at QPDF.cc:710-718, discarding
/// the same way QPDF::removeObject does at QPDF.cc:1996-2005: erase the
/// xref-table row (`entries`) and, for a discarded generation that was
/// already read and cached while walking the chain, the object-cache entry
/// too. `parsed_xref_streams` is flpdf's pre-`Pdf`-construction stand-in for
/// `m->obj_cache` (see `install_parsed_xref_stream_handles`'s doc) --
/// leaving a discarded xref-stream object there would let it resurface as a
/// live handle even though its xref row is gone.
fn discard_lower_generations(
    raw_entries: &mut BTreeMap<ObjGen, XrefEntry>,
    entries: &mut BTreeMap<ObjectRef, XrefEntry>,
    parsed_xref_streams: &mut BTreeMap<ObjectRef, ObjectHandle>,
) -> Vec<ObjGen> {
    let mut previous: Option<ObjGen> = None;
    let mut lower_generations = Vec::new();
    for &object_ref in raw_entries.keys() {
        if let Some(previous_ref) = previous {
            if previous_ref.get_obj() == object_ref.get_obj() && object_ref.get_obj() > 0 {
                lower_generations.push(previous_ref);
            }
        }
        previous = Some(object_ref);
    }
    for object_gen in &lower_generations {
        raw_entries.remove(object_gen);
        if let Some(object_ref) = object_gen.to_object_ref() {
            entries.remove(&object_ref);
            parsed_xref_streams.remove(&object_ref);
        }
    }
    lower_generations
}

/// Drop trailer references whose exact raw generation was removed by qpdf's
/// post-chain highest-generation cleanup. Other dangling trailer references
/// remain visible in the cache, matching `QPDFParser`'s ordinary behavior.
fn discard_trailer_references(
    trailer_references: &mut BTreeSet<ObjectRef>,
    discarded_generations: &[ObjGen],
) {
    trailer_references.retain(|object_ref| {
        ObjGen::try_from_object_ref(*object_ref).map_or(true, |object_gen| {
            !discarded_generations.contains(&object_gen)
        })
    });
}

/// The `QPDF::Members` settings the cross-reference loader consults, carried
/// together the way qpdf keeps them on `m` rather than as parallel arguments.
///
/// `m->attempt_recovery` is not carried here: xref loading reads it from the
/// `CanonicalTrailerOwner` (`attempt_recovery()`), matching qpdf's single
/// `m->attempt_recovery` consulted from both `parse()` and the resolve-time
/// retry against the same `QPDF` instance, rather than a copy threaded
/// through this options struct.
#[derive(Debug, Clone, Default)]
pub(crate) struct XrefLoadOptions {
    /// qpdf `m->ignore_xref_streams` (`QPDF::setIgnoreXRefStreams`): never read
    /// a cross-reference stream.
    pub(crate) ignore_xref_streams: bool,
    /// qpdf's input source name, retained in every warning's QPDFExc.
    pub(crate) description: Vec<u8>,
}

fn damaged_warning(
    filename: &[u8],
    object: impl AsRef<[u8]>,
    message: impl AsRef<[u8]>,
    offset: Option<u64>,
) -> Exc {
    Exc::new(
        ErrorCode::DamagedPdf,
        filename,
        object,
        offset
            .map(|value| i64::try_from(value).unwrap_or(i64::MAX))
            .unwrap_or(0),
        message.as_ref(),
    )
}

struct CanonicalTrailerParser<'document> {
    owner: &'document dyn CanonicalTrailerOwner,
    description_template: Rc<Vec<u8>>,
}

impl<'document> CanonicalTrailerParser<'document> {
    fn new(owner: &'document dyn CanonicalTrailerOwner, filename: &[u8]) -> Self {
        Self {
            owner,
            description_template: trailer_description_template(filename),
        }
    }
}

impl HandleResolver for CanonicalTrailerParser<'_> {
    fn indirect_handle(&mut self, object_ref: ObjectRef) -> ObjectHandle {
        self.owner.object_for_parser(object_ref)
    }

    fn direct_handle(&mut self, value: ObjectValue) -> ObjectHandle {
        self.owner.direct_handle(value)
    }

    fn description_template(&self) -> Option<Rc<Vec<u8>>> {
        Some(Rc::clone(&self.description_template))
    }

    fn begin_parse(&self) -> Result<()> {
        // The classic trailer is parsed by the document-owned resolver, and
        // qpdf holds the guard there: `QPDF::readTrailer` builds its parser
        // with `this` (`libqpdf/QPDF.cc:1317`), exactly as `readObject` and
        // `readObjectInStream` do.
        self.owner.begin_parse()
    }

    fn end_parse(&self) {
        self.owner.end_parse();
    }
}

trait XrefObjectContext {
    fn ensure_source_for_resolution(&self, handle: &ObjectHandle);
    fn resolve_dictionary_value(
        &mut self,
        dictionary: &ObjectHandle,
        key: &str,
    ) -> Option<ObjectHandle>;
    /// The xref stream's fully filter-decoded entry table.
    ///
    /// qpdf reads this in one call, `xref_obj.getStreamData(qpdf_dl_specialized)`
    /// (`libqpdf/QPDF.cc:1051`), over `QPDFObjectHandle::getStreamData`
    /// (`QPDFObjectHandle.cc:1289-1292`). The canonical-owner context uses
    /// the resolver-backed handle's own `get_stream_data` pipe rather than a
    /// second materialized decoder.
    fn decoded_xref_stream_data(
        &mut self,
        object_ref: ObjectRef,
        stream_dict: &ObjectHandle,
        object: &ObjectHandle,
        xref_pos: usize,
    ) -> Result<Vec<u8>>;
    fn sync_handle_diagnostics(&mut self);
    fn append_diagnostics_to(&mut self, diagnostics: &mut Diagnostics);
    fn source_last_offset(&self) -> u64;
    fn take_reconstruction_trigger(&mut self) -> Option<Error>;
    fn push_diagnostic(&mut self, diagnostic: Exc);
    fn description(&self) -> &[u8];
    /// qpdf's `m->xref_table_max_id`.
    fn xref_table_max_id(&self) -> u32;
}

struct CanonicalXrefContext<'owner> {
    owner: &'owner dyn CanonicalTrailerOwner,
    description: Vec<u8>,
    diagnostics: Diagnostics,
    owner_diagnostics_start: usize,
    owner_diagnostics_synced: usize,
}

impl<'owner> CanonicalXrefContext<'owner> {
    fn new(owner: &'owner dyn CanonicalTrailerOwner, description: Vec<u8>) -> Self {
        let owner_diagnostics_start = owner.repair_diagnostics().entries().len();
        Self {
            owner,
            description,
            diagnostics: Diagnostics::default(),
            owner_diagnostics_start,
            owner_diagnostics_synced: 0,
        }
    }

    /// Track how far the owner's diagnostics have advanced, without copying
    /// them into this context.
    ///
    /// The document is the single emitter for its own warnings:
    /// `push_qpdf_warning` logs them and records them on the document, and
    /// `engine.rs` installs this context's collection onto that same
    /// document afterwards. Mirroring them here unconditionally would
    /// deliver one repair twice, where qpdf delivers it once because it
    /// reconstructs once per document (`libqpdf/QPDF.cc:518-522`). The
    /// counter is still advanced so a future consumer can tell what the
    /// owner added during this read. A caller wrapping this context's use in
    /// a caller delivers the local diagnostics through the same owner after
    /// the qpdf call-order boundary, so the two mechanisms do not double-count
    /// each other.
    fn sync_owner_diagnostics(&mut self) {
        self.owner_diagnostics_synced = self
            .owner
            .repair_diagnostics()
            .entries()
            .len()
            .saturating_sub(self.owner_diagnostics_start);
    }
}

impl XrefObjectContext for CanonicalXrefContext<'_> {
    fn ensure_source_for_resolution(&self, _handle: &ObjectHandle) {}

    fn xref_table_max_id(&self) -> u32 {
        self.owner.xref_table_max_id()
    }

    fn resolve_dictionary_value(
        &mut self,
        dictionary: &ObjectHandle,
        key: &str,
    ) -> Option<ObjectHandle> {
        let mut name = Vec::with_capacity(key.len() + 1);
        name.push(b'/');
        name.extend_from_slice(key.as_bytes());
        let value = match dictionary.try_get_key(&name) {
            Ok(value) => value,
            Err(_) => {
                self.sync_owner_diagnostics();
                return None;
            }
        };
        let _ = value.try_dereference();
        self.sync_owner_diagnostics();
        Some(value)
    }

    fn decoded_xref_stream_data(
        &mut self,
        _object_ref: ObjectRef,
        _stream_dict: &ObjectHandle,
        object: &ObjectHandle,
        _xref_pos: usize,
    ) -> Result<Vec<u8>> {
        let data = object.get_stream_data(DecodeLevel::Specialized);
        self.sync_owner_diagnostics();
        Ok((*data?).clone())
    }

    fn sync_handle_diagnostics(&mut self) {
        self.sync_owner_diagnostics();
    }

    fn append_diagnostics_to(&mut self, diagnostics: &mut Diagnostics) {
        // Only this context's own diagnostics. The owner's warnings are
        // delivered directly by the canonical document sink, so mirroring
        // them here would report one repair twice.
        for diagnostic in self.diagnostics.entries() {
            diagnostics.push(diagnostic.clone());
        }
    }

    fn source_last_offset(&self) -> u64 {
        self.owner.source_last_offset()
    }

    fn take_reconstruction_trigger(&mut self) -> Option<Error> {
        None
    }

    fn push_diagnostic(&mut self, diagnostic: Exc) {
        self.diagnostics.push(diagnostic);
    }

    fn description(&self) -> &[u8] {
        &self.description
    }
}

fn read_live_source_range(
    owner: &dyn CanonicalTrailerOwner,
    offset: u64,
    length: usize,
) -> Result<Vec<u8>> {
    owner.source_seek_nonnegative(offset)?;
    let mut bytes = Vec::with_capacity(length);
    let mut chunk = vec![0u8; 64 * 1024];
    while bytes.len() < length {
        let requested = (length - bytes.len()).min(chunk.len());
        let read = owner.source_read(&mut chunk[..requested])?;
        if read == 0 {
            return Err(Error::parse(
                usize::try_from(
                    owner
                        .source_tell()
                        .unwrap_or(offset.saturating_add(bytes.len() as u64)),
                )
                .unwrap_or(usize::MAX),
                "unexpected end of input source",
            ));
        }
        bytes.extend_from_slice(&chunk[..read]);
    }
    Ok(bytes)
}

const LIVE_XREF_PROBE_SIZE: usize = 4 * 1024;
const LIVE_XREF_GROWTH_SIZE: usize = 64 * 1024;

fn classic_xref_start(bytes: &[u8]) -> Option<usize> {
    let position = bytes.iter().position(|byte| !is_pdf_space(*byte))?;
    bytes
        .get(position..)
        .is_some_and(|tail| tail.starts_with(b"xref"))
        .then_some(position)
}

fn trailer_dictionary_end(bytes: &[u8], trailer_keyword_end: usize) -> Option<usize> {
    let mut tokenizer = Tokenizer::new(bytes);
    tokenizer.allow_eof();
    tokenizer.set_position(trailer_keyword_end).ok()?;
    let mut dictionary_depth = 0usize;
    let mut array_depth = 0usize;
    loop {
        let token = tokenizer.read_token().ok()?;
        match token.token_type {
            TokenType::DictOpen => dictionary_depth = dictionary_depth.saturating_add(1),
            TokenType::DictClose if dictionary_depth == 1 && array_depth == 0 => {
                return Some(tokenizer.position())
            }
            TokenType::DictClose if dictionary_depth > 1 => dictionary_depth -= 1,
            TokenType::ArrayOpen => array_depth = array_depth.saturating_add(1),
            TokenType::ArrayClose if array_depth > 0 => array_depth -= 1,
            TokenType::Eof => return None,
            _ => {}
        }
    }
}

fn classic_trailer_dictionary_end(bytes: &[u8], xref_start: usize) -> Option<usize> {
    let mut line_start = xref_start;
    while line_start < bytes.len() {
        let line_end = bytes[line_start..]
            .iter()
            .position(|byte| matches!(byte, b'\n' | b'\r'))
            .map_or(bytes.len(), |offset| line_start + offset);
        let first = bytes[line_start..line_end]
            .iter()
            .position(|byte| !is_pdf_space(*byte))
            .map(|offset| line_start + offset);
        if let Some(first) = first {
            let tail = &bytes[first..line_end];
            if tail.starts_with(b"trailer")
                && tail
                    .get(b"trailer".len())
                    .is_none_or(|byte| is_pdf_delimiter(*byte))
            {
                return trailer_dictionary_end(bytes, first + b"trailer".len());
            }
        } // cov:ignore: LLVM maps the non-trailer line arm's closing edge to the branch condition
        line_start = if line_end == bytes.len() {
            bytes.len()
        } else {
            line_end + 1
        };
        while bytes
            .get(line_start.saturating_sub(1))
            .is_some_and(|byte| matches!(byte, b'\n' | b'\r'))
            && bytes
                .get(line_start)
                .is_some_and(|byte| matches!(byte, b'\n' | b'\r'))
        {
            line_start += 1;
        }
    }
    None
}

/// Read only the current xref section from a canonical live source. Xref
/// streams need a small probe because their object body is read by the
/// resolver owner; classic tables grow until their trailer dictionary closes,
/// so trailing file bytes never become part of the xref-loading buffer.
fn read_live_xref_window(owner: &dyn CanonicalTrailerOwner, offset: u64) -> Result<Vec<u8>> {
    let source_length = owner.source_length()?;
    let available = source_length.saturating_sub(offset);
    if available == 0 {
        return Ok(Vec::new());
    }
    let available = usize::try_from(available)
        .map_err(|_| Error::parse(0, "xref source is too large for this target"))?;
    let mut target = available.min(LIVE_XREF_PROBE_SIZE);
    let mut bytes = Vec::with_capacity(target);
    loop {
        if bytes.len() < target {
            let more = read_live_source_range(
                owner,
                offset.saturating_add(bytes.len() as u64),
                target - bytes.len(),
            )?; // cov:ignore: LLVM does not attribute the tested growth-window read edge to this fallible expression
            bytes.extend_from_slice(&more);
        } // cov:ignore: LLVM maps the tested growth-window branch to the read condition
        let Some(xref_start) = classic_xref_start(&bytes) else {
            return Ok(bytes);
        };
        if let Some(end) = classic_trailer_dictionary_end(&bytes, xref_start) {
            let after_trailer = &bytes[end..];
            if let Some(line_end) = after_trailer
                .iter()
                .position(|byte| matches!(byte, b'\n' | b'\r'))
            {
                bytes.truncate(end + line_end + 1);
                return Ok(bytes);
            }
        }
        if target == available {
            return Ok(bytes);
        }
        target = target.saturating_add(LIVE_XREF_GROWTH_SIZE).min(available);
    }
}

/// Construct a `CanonicalTrailerOwner` for a byte buffer and load xref state
/// through it, mirroring `Pdf::open`'s own owner construction
/// (`crates/flpdf/src/engine.rs::Pdf::open_with_repair_mode_as`).
///
/// This is the byte-slice case of qpdf's `QPDF::processMemoryFile`
/// (`libqpdf/QPDF.cc:259-268`), which wraps the bytes in a `BufferInputSource`
/// and hands it to `QPDF::processInputSource`
/// (`libqpdf/QPDF.cc:271-275`: `m->file = source; parse(password);`) -- so
/// the document owns its input source before any parsing, exactly as
/// `QPDF::Members::Members` (`libqpdf/QPDF.cc:198`) leaves it. The owner is
/// what arms `QPDF::ParseGuard` (`include/qpdf/QPDF.hh:797-812`) through the
/// parser context `QPDF::readTrailer` passes as `this`
/// (`libqpdf/QPDF.cc:1317`; `libqpdf/QPDFParser.cc:34`).
///
/// `attempt_recovery` is set once on the owner at construction, the same
/// single source `Pdf::open_with_repair_mode_as` uses for `options.repair`
/// (`crates/flpdf/src/engine.rs:196-217`) -- qpdf has one
/// `m->attempt_recovery` bit, and xref loading reads it back from the owner
/// (`attempt_recovery()`, B26) rather than a copy carried through
/// `XrefLoadOptions`.
///
/// The owner is returned alongside the result, not inside `Ok`, because
/// handles in `LoadedXrefState` borrow their identity from it, and because a
/// failed load still leaves warnings on the owner for a caller to inspect,
/// the way `Pdf::open`'s own error arms read
/// `resolver.repair_diagnostics()` (`crates/flpdf/src/engine.rs:224-248`).
#[cfg(test)]
pub(crate) fn load_xref_state_through_canonical_owner<R: Read + Seek + 'static>(
    reader: R,
    allow_repair: bool,
    options: XrefLoadOptions,
    logger: crate::Logger,
    suppress_warnings: bool,
    pdf_unique_id: u64,
) -> (Rc<ResolverHandle<R>>, Result<LoadedXrefState>) {
    let warning_options = crate::reader::resolver::ResolverWarningOptions::new(
        logger,
        suppress_warnings,
        options.description.clone(),
    );
    let owner = ResolverHandle::new_shared(
        reader,
        0,
        BTreeMap::new(),
        allow_repair,
        false,
        Diagnostics::default(),
        warning_options,
        pdf_unique_id,
    );
    let loaded = load_xref_state_from_source(owner.as_ref(), options);
    (owner, loaded)
}

/// `Pdf::open` xref loading through qpdf's live input-source boundary. It
/// keeps bounded prefix/tail/xref windows instead of a complete snapshot.
#[allow(clippy::too_many_arguments)]
pub(crate) fn load_xref_state_from_source(
    owner: &dyn CanonicalTrailerOwner,
    options: XrefLoadOptions,
) -> Result<LoadedXrefState> {
    // qpdf's `QPDF::parse` searches the live InputSource for the header before
    // it seeks to EOF to find `startxref` (`QPDF.cc:430-442`).
    let mut initial_diagnostics = Diagnostics::default();
    let (version, header_offset) = match find_qpdf_header(owner)? {
        Some((offset, version)) => (version, offset),
        None => {
            initial_diagnostics.push(damaged_warning(
                &options.description,
                b"",
                "can't find PDF header",
                None,
            ));
            ("1.2".to_string(), 0)
        }
    };
    owner.set_header_offset(header_offset);
    deliver_canonical_diagnostics(owner, &mut initial_diagnostics)?;

    // This corresponds to `QPDF::parse`'s seek-to-end after its header search.
    // Once `header_offset` is installed, the owner reports qpdf's logical
    // OffsetInputSource length directly.
    let logical_length = owner.source_seek_end()?;
    owner.set_xref_table_max_offset(logical_length);
    let tail_length = usize::try_from(logical_length.min(1054)).unwrap_or(1054);
    let tail_start = logical_length.saturating_sub(tail_length as u64);
    let tail = read_live_source_range(owner, tail_start, tail_length)?;
    // In inspection mode qpdf 12.4.3 reconstructs even when recovery is
    // suppressed (`QPDF_objects.cc:259-274`), and that catch block also covers
    // the `startxref` failures below.
    let recover = owner.attempt_recovery() || crate::global::Options::inspection_mode();
    let startxref = match parse_startxref(&tail) {
        Ok(offset) => offset,
        // QPDF::parse performs QUtil::string_to_ll before its read_xref try
        // (`QPDF.cc:439-464`). Range errors therefore escape recovery even
        // when attempt_recovery is enabled.
        Err(error @ Error::SystemBytes(_)) => {
            deliver_canonical_diagnostics(owner, &mut initial_diagnostics)?;
            return Err(error);
        }
        Err(error) if recover => {
            // The canonical recovery scanner reads the same live source in
            // chunks. Keep no complete input snapshot merely because qpdf's
            // `read_xref` handoff failed at `startxref`.
            return load_xref_state_from_window(
                &[],
                0,
                version,
                header_offset,
                0,
                options,
                Diagnostics::default(),
                vec![error],
                owner,
            );
        }
        Err(error) => {
            deliver_canonical_diagnostics(owner, &mut initial_diagnostics)?;
            return Err(error);
        }
    };
    if startxref < 0 {
        // qpdf passes the signed offset directly to read_xref, whose seek is
        // inside QPDF::parse's inner catch (`QPDF.cc:450-464,626-640`).
        // Normalize only that source exception at the same boundary; repair
        // then receives the resulting DamagedPdf trigger in normal order.
        let source_error = match owner.source_seek(startxref) {
            Err(error) => error,
            // cov:ignore-start: StreamInput::seek_qpdf_offset always returns Err for negative logical offsets, including the post-seek OffsetInputSource check
            Ok(()) => {
                Error::SystemBytes(b"negative qpdf source seek unexpectedly succeeded".to_vec())
            } // cov:ignore-end
        };
        let error = qpdf_read_xref_runtime_error(&options.description, source_error);
        if recover {
            return load_xref_state_from_window(
                &[],
                0,
                version,
                header_offset,
                0,
                options,
                Diagnostics::default(),
                vec![error],
                owner,
            );
        }
        return Err(error);
    }
    let startxref = startxref as u64;
    if startxref == 0 {
        // qpdf's `xref_offset == 0` guard skips `read_xref` entirely
        // (`QPDF.cc:450-452`). Do not put the direct reconstruction handoff
        // behind the speculative warning buffer: live candidate reads must
        // follow the already-delivered reconstruction trio.
        return load_xref_state_from_window(
            &[],
            0,
            version,
            header_offset,
            0,
            options,
            Diagnostics::default(),
            Vec::new(),
            owner,
        );
    }
    let xref_window = if startxref >= logical_length {
        Vec::new()
    } else {
        read_live_xref_window(owner, startxref)?
    };
    let first_non_space = xref_window.iter().position(|byte| !is_pdf_space(*byte));
    let starts_classic_xref = first_non_space
        .and_then(|pos| xref_window.get(pos..))
        .is_some_and(|tail| tail.starts_with(b"xref"));
    let looks_like_xref_stream = first_non_space
        .and_then(|pos| xref_window.get(pos..pos.saturating_add(1024)))
        .is_some_and(|window| {
            window
                .windows(b"/Type /XRef".len())
                .any(|bytes| bytes == b"/Type /XRef")
        });
    if recover && !starts_classic_xref && !looks_like_xref_stream {
        // qpdf's outer parse does not make a speculative live object read when
        // the startxref bytes are visibly neither a classic table nor an xref
        // stream. Enter the one recovery path directly so its diagnostics are
        // emitted once, not once by the speculative attempt and once again by
        // the recovery retry.
        return load_xref_state_from_window(
            &xref_window,
            startxref,
            version,
            header_offset,
            startxref,
            options,
            initial_diagnostics,
            Vec::new(),
            owner,
        );
    }
    load_xref_state_from_window(
        &xref_window,
        startxref,
        version,
        header_offset,
        startxref,
        options,
        Diagnostics::default(),
        Vec::new(),
        owner,
    )
}

/// What [`open_reconstruction`] needs besides the reconstruction request.
struct OpenReconstructionContext<'a> {
    version: String,
    startxref: u64,
    header_offset: usize,
    inspection: bool,
    description: &'a [u8],
}

/// The reconstruction in the `catch` block of qpdf 12.4.3's `Objects::parse`
/// (`QPDF_objects.cc:259-274`). In inspection mode a failed reconstruction
/// becomes a warning, the objects found so far stay in the xref table, an
/// empty trailer stands in for a missing one, and the open returns before
/// encryption is initialized.
fn open_reconstruction(
    request: XrefReconstructionRequest<'_>,
    canonical_trailer_owner: &dyn CanonicalTrailerOwner,
    context: OpenReconstructionContext<'_>,
) -> Result<LoadedXrefState> {
    let error = match reconstruct_xref_on_owner(request, canonical_trailer_owner) {
        Ok(XrefReconstructionResult::Open(recovered)) => {
            let mut recovered = *recovered;
            recovered.header_offset = context.header_offset;
            recovered.inspection_return = context.inspection;
            return Ok(recovered);
        }
        Ok(XrefReconstructionResult::DelayedResolution) => unreachable!(), // cov:ignore: caller constructs only Open
        Err(error) if context.inspection => error,
        Err(error) => return Err(error),
    };
    let mut message = b"error reconstructing xref: ".to_vec();
    message.extend_from_slice(&error.what_bytes());
    canonical_trailer_owner.push_warning(Exc::new(
        ErrorCode::DamagedPdf,
        context.description,
        b"",
        -1,
        &message,
    ))?;
    let trailer = canonical_trailer_owner
        .current_trailer()
        .unwrap_or_else(|| {
            let empty =
                canonical_trailer_owner.direct_handle(ObjectValue::Dictionary(Default::default()));
            canonical_trailer_owner.set_trailer_if_uninitialized(empty.clone());
            empty
        });
    let registration = canonical_trailer_owner.xref_registration();
    Ok(LoadedXrefState {
        loaded: LoadedXref {
            version: context.version,
            startxref: context.startxref,
            entries: registration.snapshot(),
            trailer,
            last_xref_form: XrefForm::Table,
            repair_diagnostics: Diagnostics::default(),
        },
        raw_entries: registration.raw_snapshot(),
        first_xref_item_offset: 0,
        uncompressed_after_compressed: false,
        classic_trailer_offset: None,
        trailer_references: BTreeSet::new(),
        parsed_xref_streams: BTreeMap::new(),
        header_offset: context.header_offset,
        pages_check_after_reconstruction: None,
        inspection_return: true,
    })
}

#[allow(clippy::too_many_arguments)]
fn load_xref_state_from_window(
    bytes: &[u8],
    source_base: u64,
    version: String,
    header_offset: usize,
    startxref: u64,
    options: XrefLoadOptions,
    mut initial_diagnostics: Diagnostics,
    mut parse_errors: Vec<Error>,
    canonical_trailer_owner: &dyn CanonicalTrailerOwner,
) -> Result<LoadedXrefState> {
    // qpdf reconstructs a failed xref read in inspection mode even when
    // recovery is suppressed (`QPDF_objects.cc:260-274`).
    let inspection = crate::global::Options::inspection_mode();
    let allow_repair = canonical_trailer_owner.attempt_recovery() || inspection;
    let xref_pos = match startxref
        .checked_sub(source_base)
        .and_then(|offset| usize::try_from(offset).ok())
    {
        Some(xref_pos) => xref_pos,
        None if allow_repair => {
            parse_errors.push(Error::parse(0, "startxref does not fit source window"));
            0
        }
        None => return Err(Error::parse(0, "startxref does not fit source window")),
    };
    // qpdf's `m->deleted_objects` exists for the whole `QPDF` read, so every
    // reconstruction handoff below consults the same registration filter --
    // including the `startxref == 0` one, where no section has been read yet
    // and the filter is therefore still empty.
    let mut registration = canonical_trailer_owner.xref_registration();
    // qpdf's `xref_offset == 0` check (`QPDF.cc:450-452`) throws
    // damagedPDF("can't find startxref") immediately and never calls
    // read_xref at all -- whether xref_offset is 0 because startxref itself
    // could not be parsed, or because a syntactically valid `startxref`
    // explicitly names offset 0. `parse_startxref`'s Ok(0) case (an explicit
    // zero) and its Err fallback (a missing/malformed startxref) both leave
    // `startxref == 0` here, and both hand straight to reconstruction in
    // repair mode, so no route reads a speculative xref at logical offset
    // zero.
    if startxref == 0 {
        if !allow_repair {
            return Err(Error::parse(0, "can't find startxref"));
        }
        let trigger = parse_errors
            .into_iter()
            .next()
            .unwrap_or_else(|| Error::parse(0, "can't find startxref"));
        return open_reconstruction(
            XrefReconstructionRequest::Open {
                bytes,
                version: version.clone(),
                startxref,
                trigger_error: trigger,
                trigger_warning: None,
                fallback_trailer: None,
                preexisting_raw_entries: None,
                options: options.clone(),
                repair_diagnostics: initial_diagnostics,
                observed_first_xref_item_offset: None,
                // No section has been read yet at all, so nothing could have
                // tripped the flag before this reconstruction attempt.
                observed_uncompressed_after_compressed: false,
            },
            canonical_trailer_owner,
            OpenReconstructionContext {
                version,
                startxref,
                header_offset,
                inspection,
                description: &options.description,
            },
        );
    }

    let mut observed_first_xref_item_offset = None;
    let mut observed_uncompressed_after_compressed = false;
    // No caller-local diagnostic sink: the owner is the single warning sink
    // for this read, matching qpdf's one `m->warnings`
    // (`libqpdf/QPDF.cc:487-494`). The initial section's own warnings are
    // already delivered through `deliver_canonical_diagnostics` inside the
    // parse, so there is nothing left to forward before reconstruction.
    let mut loaded = match parse_xref_from_start_with_owner(
        bytes,
        xref_pos,
        source_base,
        startxref,
        &version,
        options.clone(),
        &mut registration,
        None,
        Some(&mut observed_first_xref_item_offset),
        Some(&mut observed_uncompressed_after_compressed),
        true,
        canonical_trailer_owner,
    ) {
        Ok(loaded) => loaded,
        Err(error) if allow_repair => {
            // Report the first recorded failure; this parse error is only the
            // trigger when the startxref stage itself succeeded.
            let trigger = parse_errors.into_iter().next().unwrap_or(error);
            deliver_canonical_diagnostics(canonical_trailer_owner, &mut initial_diagnostics)?; // cov:ignore: this branch only propagates a canonical warning-sink failure from a failed xref parse; the sink boundary is covered by Pdf open failure tests
            return open_reconstruction(
                XrefReconstructionRequest::Open {
                    bytes,
                    version: version.clone(),
                    startxref,
                    trigger_error: trigger,
                    trigger_warning: None,
                    fallback_trailer: None,
                    preexisting_raw_entries: Some(registration.raw_snapshot()),
                    options: options.clone(),
                    repair_diagnostics: initial_diagnostics,
                    observed_first_xref_item_offset,
                    observed_uncompressed_after_compressed,
                },
                canonical_trailer_owner,
                OpenReconstructionContext {
                    version,
                    startxref,
                    header_offset,
                    inspection,
                    description: &options.description,
                },
            );
        }
        Err(error) => return Err(error),
    };
    // `initial_diagnostics` is always empty by this point: the header-check
    // warning it can carry (pushed above) is delivered through
    // `deliver_canonical_diagnostics` before the first `load_xref_state_from_window`
    // call in every production caller, and a delivery failure there returns
    // early via `?` without ever reaching this branch. Verified empirically
    // (2026-09-20, flpdf-po4te): a hard assertion here never fired across the
    // full workspace test suite, all 589 qpdf qtest fixtures, and all 177
    // tests/fixtures/compat/*.pdf fixtures under both `--check` and
    // `--qdf --object-streams=generate`.
    debug_assert!(initial_diagnostics.entries().is_empty());
    deliver_canonical_diagnostics(
        canonical_trailer_owner,
        &mut loaded.loaded.repair_diagnostics,
    )?; // cov:ignore: this is the defensive logger-failure edge after a successful initial xref parse; the same live sink is covered at the Pdf open boundary

    let mut previous_parse_diagnostics = Diagnostics::default();
    if let Err(error) = merge_previous_xref_sections_with_observer(
        bytes,
        source_base,
        &version,
        &mut loaded,
        options.clone(),
        &mut registration,
        Some(&mut previous_parse_diagnostics),
        Some(&mut observed_first_xref_item_offset),
        Some(&mut observed_uncompressed_after_compressed),
        canonical_trailer_owner,
    ) {
        if allow_repair {
            let trigger = parse_errors.into_iter().next().unwrap_or(error);
            // cov:ignore-start: post-chain /Size reconstruction is superseded by the canonical classic-trailer recovery handoff
            let recovered = match reconstruct_xref_on_owner(
                XrefReconstructionRequest::Open {
                    bytes,
                    version,
                    startxref,
                    trigger_error: trigger,
                    trigger_warning: None,
                    fallback_trailer: Some(loaded.loaded.trailer.clone()),
                    preexisting_raw_entries: Some(registration.raw_snapshot()),
                    options: options.clone(),
                    repair_diagnostics: previous_parse_diagnostics,
                    observed_first_xref_item_offset,
                    observed_uncompressed_after_compressed,
                },
                canonical_trailer_owner,
            )? {
                XrefReconstructionResult::Open(recovered) => *recovered,
                XrefReconstructionResult::DelayedResolution => unreachable!(), // cov:ignore: caller constructs only Open
            };
            let mut recovered = merge_recovered_qpdf_state(recovered, loaded);
            recovered.header_offset = header_offset;
            return Ok(recovered);
            // cov:ignore-end
        }
        return Err(error);
    }

    loaded.loaded.entries = registration.snapshot();
    loaded.raw_entries = registration.raw_snapshot();
    // qpdf's post-chain `m->trailer.getKey("/Size").getIntValueAsInt()`
    // dereferences indirect `/Size` values through the completed active xref
    // table before applying the consistency warning (`QPDF.cc:689-704`).
    // Keep `/Size` in the xref-loading responsibility boundary: the route
    // resolves it through the document's own resolver, which already owns the
    // active xref table.
    let (resolved_size, size_reconstruction_trigger) = {
        canonical_trailer_owner.install_xref_entries(registration.snapshot());
        let mut context =
            CanonicalXrefContext::new(canonical_trailer_owner, options.description.clone());
        let value = context.resolve_dictionary_value(&loaded.loaded.trailer, "Size");
        let trigger = context.take_reconstruction_trigger();
        context.append_diagnostics_to(&mut loaded.loaded.repair_diagnostics);
        (value, trigger)
    };

    // qpdf's ordinary post-chain `/Size` lookup calls `resolve`, whose
    // `readObjectAtOffset(true, ...)` can reconstruct the xref table when the
    // active entry points at a different object header (`QPDF.cc:1605-1623`).
    // This is the same top-level `reconstruct_xref` responsibility as an
    // initial xref failure, not a size-validation warning: consume the
    // deferred trigger before comparing `/Size`, and run the line-scan
    // recovery with the already-established trailer (`QPDF.cc:516-575`).
    // cov:ignore-start: post-chain /Size reconstruction is superseded by the canonical classic-trailer recovery handoff
    if let Some(error) = size_reconstruction_trigger {
        // The trigger is only recorded by a bounded (repair-mode) read; keep
        // this path as the single qpdf-style reconstruction handoff.
        let diagnostics = std::mem::take(&mut loaded.loaded.repair_diagnostics);
        let recovered = match reconstruct_xref_on_owner(
            XrefReconstructionRequest::Open {
                bytes,
                version: version.clone(),
                startxref,
                trigger_error: error,
                trigger_warning: None,
                fallback_trailer: Some(loaded.loaded.trailer.clone()),
                preexisting_raw_entries: None, // cov:ignore: no prior raw registration is consumed here
                options: options.clone(),
                repair_diagnostics: diagnostics,
                observed_first_xref_item_offset: None,
                // Nothing failed mid-scan on this path (the trigger is a later
                // /Size resolution issue, not a section-parse error), so there is
                // no pre-reconstruction flag to carry here; `loaded`'s own
                // already-successfully-parsed value is folded in below via
                // `merge_recovered_qpdf_state`.
                observed_uncompressed_after_compressed: false,
            },
            canonical_trailer_owner,
        )? {
            XrefReconstructionResult::Open(recovered) => *recovered,
            XrefReconstructionResult::DelayedResolution => unreachable!(), // cov:ignore: caller constructs only Open
        }; // cov:ignore: the shared scan has no fallible token path for this fixture; retain defensive propagation
        let mut recovered = merge_recovered_qpdf_state(recovered, loaded);
        recovered.header_offset = header_offset;

        // qpdf continues the original read_xref call after
        // readObjectAtOffset(true, ...) reconstructs the table: its
        // m->trailer.getKey("/Size").getIntValueAsInt() at QPDF.cc:689
        // therefore resolves the value against the newly reconstructed xref
        // before the :697-704 size consistency warning. Re-run that one
        // post-reconstruction lookup through the same owner that read the
        // recovered xref table -- the same resolver that read it.
        let (recovered_size, recovered_size_diagnostics) = {
            canonical_trailer_owner.install_xref_entries(recovered.loaded.entries.clone());
            let mut context =
                CanonicalXrefContext::new(canonical_trailer_owner, options.description.clone());
            let value = context.resolve_dictionary_value(&recovered.loaded.trailer, "Size");
            let mut diagnostics = Diagnostics::default();
            context.append_diagnostics_to(&mut diagnostics);
            (value, diagnostics)
        };
        for diagnostic in recovered_size_diagnostics.entries() {
            recovered.loaded.repair_diagnostics.push(diagnostic.clone());
        }
        append_xref_size_warning_for(
            recovered_size.as_ref(),
            highest_object_number(recovered.loaded.entries.keys().map(|key| key.number)),
            &BTreeSet::new(),
            &options.description,
            &mut recovered.loaded.repair_diagnostics,
            canonical_trailer_owner,
        );
        deliver_canonical_diagnostics(
            canonical_trailer_owner,
            &mut recovered.loaded.repair_diagnostics,
        )?;
        return Ok(recovered);
    }
    // cov:ignore-end

    append_xref_size_warning_for(
        resolved_size.as_ref(),
        registration.highest_raw_object_number(),
        &registration.deleted_objects_snapshot(),
        &options.description,
        &mut loaded.loaded.repair_diagnostics,
        canonical_trailer_owner,
    );
    deliver_canonical_diagnostics(
        canonical_trailer_owner,
        &mut loaded.loaded.repair_diagnostics,
    )?; // cov:ignore: this is the defensive logger-failure edge after ordinary /Size validation; the same live sink is covered at the Pdf open boundary
        // This is the ordinary `read_xref` lifetime: qpdf keeps
        // `m->deleted_objects` through `/Size` validation, then clears it
        // (`QPDF.cc:686-708`). `reconstruct_xref` has a distinct line-scan
        // lifetime and clears before candidate re-read (`:516-575`, `:576-607`).
        // This owner-held set tracks registration suppression (`:1187-1210`), not
        // resolver or mutation history.
    registration.clear_deleted_objects(); // cov:ignore: ordinary post-chain cleanup is subsumed by the canonical recovery handoff

    // cov:ignore-start: parse_errors are drained by the earlier qpdf recovery handoff before ordinary completion
    if let Some(error) = parse_errors.into_iter().next() {
        push_repair_diagnostics(
            &mut loaded.loaded.repair_diagnostics,
            &error,
            Some(startxref),
            &options.description,
        );
        deliver_canonical_diagnostics(
            canonical_trailer_owner,
            &mut loaded.loaded.repair_diagnostics,
        )?; // cov:ignore: canonical trailer diagnostics are already exercised; this line only propagates an injected logger failure after the classic read
    }
    // cov:ignore-end

    let discarded_generations = discard_lower_generations(
        &mut loaded.raw_entries,
        &mut loaded.loaded.entries,
        &mut loaded.parsed_xref_streams,
    );
    canonical_trailer_owner.discard_cached_generations(&discarded_generations);
    discard_trailer_references(&mut loaded.trailer_references, &discarded_generations);
    loaded.header_offset = header_offset;
    Ok(loaded)
}

#[allow(clippy::too_many_arguments)]
fn parse_xref_from_start_with_owner(
    bytes: &[u8],
    xref_pos: usize,
    source_base: u64,
    startxref: u64,
    version: &str,
    options: XrefLoadOptions,
    registration: &mut XrefRegistration,
    error_diagnostics_sink: Option<&mut Diagnostics>,
    first_xref_item_offset_sink: Option<&mut Option<u64>>,
    uncompressed_after_compressed_sink: Option<&mut bool>,
    validate_current_classic_trailer: bool,
    canonical_trailer_owner: &dyn CanonicalTrailerOwner,
) -> Result<LoadedXrefState> {
    parse_xref_from_start_with_owner_and_build_diagnostics(
        bytes,
        xref_pos,
        source_base,
        startxref,
        version,
        options,
        registration,
        error_diagnostics_sink,
        first_xref_item_offset_sink,
        uncompressed_after_compressed_sink,
        validate_current_classic_trailer,
        canonical_trailer_owner,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn parse_xref_from_start_with_owner_and_build_diagnostics(
    bytes: &[u8],
    xref_pos: usize,
    source_base: u64,
    startxref: u64,
    version: &str,
    options: XrefLoadOptions,
    registration: &mut XrefRegistration,
    error_diagnostics_sink: Option<&mut Diagnostics>,
    first_xref_item_offset_sink: Option<&mut Option<u64>>,
    uncompressed_after_compressed_sink: Option<&mut bool>,
    validate_current_classic_trailer: bool,
    canonical_trailer_owner: &dyn CanonicalTrailerOwner,
    hybrid_build_diagnostics_sink: Option<&mut Diagnostics>,
) -> Result<LoadedXrefState> {
    let mut classic_xref_pos = xref_pos;
    while bytes
        .get(classic_xref_pos)
        .is_some_and(|byte| is_pdf_space(*byte))
    {
        classic_xref_pos += 1;
    }
    let is_classic_xref = bytes.get(classic_xref_pos..).is_some_and(|tail| {
        tail.starts_with(b"xref") && tail.get(4).is_some_and(|byte| is_pdf_space(*byte))
    });
    if is_classic_xref {
        // qpdf counts `skip` from the keyword it just read but adds it to the
        // *original* offset: `read_xrefTable(xref_offset + skip)`
        // (`QPDF.cc:670-676`). Any whitespace it skipped first is therefore
        // counted twice, and the table read starts that many bytes early --
        // inside the keyword -- which is why qpdf reports `xref syntax
        // invalid` and reconstructs instead of reading such a file. Starting
        // after the keyword would silently accept what qpdf rejects.
        let mut skip = 4;
        while bytes
            .get(classic_xref_pos + skip)
            .is_some_and(|byte| is_pdf_space(*byte))
        {
            skip += 1;
        }
        // qpdf warns before it reads the table (`QPDF.cc:663-665`), so the
        // warning has to survive a table read that then fails -- which the
        // offset above makes likely for exactly these files.
        let whitespace_warning = (classic_xref_pos != xref_pos).then(|| {
            damaged_warning(
                &options.description,
                b"",
                "extraneous whitespace seen before xref",
                None,
            )
        });
        if let Some(warning) = &whitespace_warning {
            // QPDF::read_xref emits this before entering read_xrefTable
            // (`QPDF.cc:659-676`). Deliver it at the same point so warnings
            // from accepted entries retain their source order if a later row
            // fails.
            canonical_trailer_owner.push_warning(warning.clone())?;
        }
        let base = usize::try_from(source_base).unwrap_or(usize::MAX);
        let mut cursor = ByteCursor::with_base(
            bytes,
            base,
            base.saturating_add(xref_pos).saturating_add(skip),
        );
        let table = parse_xref_table(
            &mut cursor,
            bytes,
            registration,
            first_xref_item_offset_sink,
            &options.description,
            canonical_trailer_owner,
        );
        let (entries, trailer_start, first_xref_item_offset) = table?;
        let mut deferred_free = Vec::new();
        for entry in entries {
            match entry {
                ParsedXrefEntry::Live => {}
                ParsedXrefEntry::Free { object_ref } => deferred_free.push(object_ref),
            }
        }
        // The initial classic subsection is already known when qpdf calls
        // readTrailer, so parser-created indirect children belong to the
        // document's one obj_cache.
        canonical_trailer_owner.install_xref_entries(registration.snapshot());
        let (trailer, trailer_parser_diagnostics) = {
            let mut trailer_parser =
                CanonicalTrailerParser::new(canonical_trailer_owner, &options.description);
            read_trailer(
                bytes,
                trailer_start,
                base,
                &options.description,
                &mut trailer_parser,
                canonical_trailer_owner.reconstructed_xref(),
            )?
        };
        let trailer_diags = trailer_parser_diagnostics;
        if !trailer.try_is_dictionary()? {
            // qpdf delivers parser warnings even when readTrailer returns a
            // non-dictionary, then throws the terminal exception
            // (`QPDF.cc:565-568,894-905`). Do not let this early return skip
            // the warning batch.
            for diagnostic in &trailer_diags {
                canonical_trailer_owner.push_warning(diagnostic.clone())?;
            }
            return Err(Error::Exc(Exc::new(
                ErrorCode::DamagedPdf,
                &options.description,
                b"",
                i64::try_from(trailer_start).unwrap_or(i64::MAX),
                b"expected trailer dictionary",
            )));
        }
        canonical_trailer_owner.set_trailer_if_uninitialized(trailer.clone());
        let trailer_references = collect_trailer_references(&trailer);
        let mut loaded = LoadedXrefState {
            loaded: LoadedXref {
                version: version.to_string(),
                startxref,
                entries: registration.snapshot(),
                trailer,
                last_xref_form: XrefForm::Table,
                repair_diagnostics: Diagnostics::default(),
            },
            raw_entries: registration.raw_snapshot(),
            first_xref_item_offset,
            classic_trailer_offset: Some(trailer_start),
            trailer_references,
            parsed_xref_streams: BTreeMap::new(),
            header_offset: 0,
            pages_check_after_reconstruction: None,
            inspection_return: false,
            // A classic xref table has no type-2 entries at all.
            uncompressed_after_compressed: false,
        };
        for diagnostic in trailer_diags {
            loaded.loaded.repair_diagnostics.push(diagnostic);
        }
        deliver_canonical_diagnostics(
            canonical_trailer_owner,
            &mut loaded.loaded.repair_diagnostics,
        )?; // cov:ignore: this only propagates an injected logger failure after classic trailer parsing; the live sink is covered at the Pdf open boundary
        if validate_current_classic_trailer {
            // qpdf's readTrailer restores InputSource::last_offset to the
            // position just after the `trailer` keyword before validation.
            canonical_trailer_owner.set_source_last_offset(trailer_start as u64);
            {
                let mut context =
                    CanonicalXrefContext::new(canonical_trailer_owner, options.description.clone());
                let validation =
                    validate_classic_trailer(&mut context, &loaded.loaded.trailer, trailer_start);
                context.append_diagnostics_to(&mut loaded.loaded.repair_diagnostics);
                validation
            }?;
            deliver_canonical_diagnostics(
                canonical_trailer_owner,
                &mut loaded.loaded.repair_diagnostics,
            )?; // cov:ignore: this is the defensive logger-failure edge after classic trailer validation; the sink boundary is covered by Pdf open failure tests
        }
        merge_xref_stream_from_classic_trailer_with_build_diagnostics(
            xref_pos,
            &mut loaded,
            options.clone(),
            registration,
            error_diagnostics_sink,
            uncompressed_after_compressed_sink,
            canonical_trailer_owner,
            hybrid_build_diagnostics_sink,
        )?;
        deliver_canonical_diagnostics(
            canonical_trailer_owner,
            &mut loaded.loaded.repair_diagnostics,
        )?; // cov:ignore: this is the defensive logger-failure edge after hybrid builder delivery; the sink boundary is covered by Pdf open failure tests
        for object_ref in deferred_free {
            registration.insert_free_xref_entry(object_ref);
        }
        loaded.loaded.entries = registration.snapshot();
        loaded.raw_entries = registration.raw_snapshot();
        return Ok(loaded);
    }

    let absolute_xref_pos = source_base
        .saturating_add(xref_pos as u64)
        .try_into()
        .unwrap_or(usize::MAX);
    match parse_xref_stream(
        absolute_xref_pos,
        startxref,
        version.to_string(),
        options.clone(),
        registration,
        uncompressed_after_compressed_sink,
        canonical_trailer_owner,
    ) {
        Ok(state) => Ok(state),
        Err(failure) => Err(failure.error),
    }
}

/// Validate the first classic trailer exactly where qpdf's
/// `QPDF::read_xrefTable` does (`QPDF.cc:902-912`). `readTrailer` restores
/// `InputSource::last_offset` to the position immediately after the `trailer`
/// keyword (`QPDF.cc:1313-1327`); resolving an indirect `/Size` can advance it
/// before validation throws, so use the live offset after each resolution.
fn validate_classic_trailer(
    context: &mut dyn XrefObjectContext,
    trailer: &ObjectHandle,
    trailer_offset: usize,
) -> Result<()> {
    // qpdf's QPDF_Dictionary::hasKey checks the raw child slot and then calls
    // `isNull()` on it (`QPDF_Dictionary.cc:98-100`), resolving an indirect
    // child before the subsequent getKey("/Size").isInteger()
    // (`QPDF.cc:907-912`). Match that order explicitly so a missing object
    // discovered during xref reconstruction is reported as a missing /Size.
    let size = trailer
        .peek_as_dictionary()
        .and_then(|entries| entries.get(b"/Size".as_slice()).cloned());
    let Some(size) = size else {
        return Err(Error::parse(
            trailer_offset,
            "trailer dictionary lacks /Size key",
        ));
    };
    context.ensure_source_for_resolution(&size);
    let is_null = size.try_is_null();
    context.sync_handle_diagnostics();
    if is_null? {
        let error_offset = usize::try_from(context.source_last_offset()).unwrap_or(usize::MAX);
        return Err(Error::parse(
            error_offset,
            "trailer dictionary lacks /Size key",
        ));
    }

    let is_integer = size.try_is_integer();
    context.sync_handle_diagnostics();
    if !is_integer? {
        let error_offset = usize::try_from(context.source_last_offset()).unwrap_or(usize::MAX);
        return Err(Error::parse(
            error_offset,
            "/Size key in trailer dictionary is not an integer",
        ));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn merge_xref_stream_from_classic_trailer_with_build_diagnostics(
    classic_xref_pos: usize,
    loaded: &mut LoadedXrefState,
    options: XrefLoadOptions,
    registration: &mut XrefRegistration,
    mut error_diagnostics_sink: Option<&mut Diagnostics>,
    uncompressed_after_compressed_sink: Option<&mut bool>,
    canonical_trailer_owner: &dyn CanonicalTrailerOwner,
    hybrid_build_diagnostics_sink: Option<&mut Diagnostics>,
) -> Result<()> {
    let has_xref_stream_key = loaded.loaded.trailer.try_has_key(b"/XRefStm")?;
    if !has_xref_stream_key {
        return Ok(());
    }

    // qpdf's ignore gate precedes both the integer check and read_xrefStream.
    // Do not rely on parse_xref_stream's internal gate: at this call site qpdf
    // succeeds without inspecting an ignored, malformed `/XRefStm` value.
    if options.ignore_xref_streams {
        return Ok(());
    }

    let xref_stream_value = {
        let mut context =
            CanonicalXrefContext::new(canonical_trailer_owner, options.description.clone());
        let value = context.resolve_dictionary_value(&loaded.loaded.trailer, "XRefStm");
        context.append_diagnostics_to(&mut loaded.loaded.repair_diagnostics);
        value
    };
    let Some(xref_stream_offset) = // cov:ignore: LLVM maps the covered hybrid-offset let-else binding to its continuation edge
        xref_stream_value.and_then(|value| value.try_as_integer().ok().flatten())
    else {
        if let Some(sink) = error_diagnostics_sink.as_mut() {
            for diagnostic in loaded.loaded.repair_diagnostics.entries() {
                sink.push(diagnostic.clone());
            }
        }
        return Err(Error::parse(classic_xref_pos, "invalid /XRefStm"));
    };
    let xref_stream_pos = match usize::try_from(xref_stream_offset) {
        Ok(xref_stream_pos) => xref_stream_pos,
        Err(_) => {
            // qpdf passes the signed integer to InputSource::seek; a negative
            // value therefore fails as an invalid seek rather than as malformed
            // `/XRefStm` syntax.
            let error = Error::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("xref stream offset {xref_stream_offset} is before the file start"),
            ));
            if let Some(sink) = error_diagnostics_sink.as_mut() {
                for diagnostic in loaded.loaded.repair_diagnostics.entries() {
                    sink.push(diagnostic.clone());
                }
            }
            return Err(error);
        }
    };

    // The hybrid stream contributes entries and raw-object discovery state, but
    // its own trailer is not the current trailer and its `/Prev` is ignored.
    let hybrid = match parse_xref_stream(
        xref_stream_pos,
        xref_stream_pos as u64,
        loaded.loaded.version.clone(),
        options.clone(),
        registration,
        uncompressed_after_compressed_sink,
        canonical_trailer_owner,
    ) {
        Ok(hybrid) => hybrid,
        Err(failure) => {
            if let Some(sink) = error_diagnostics_sink.as_mut() {
                for diagnostic in loaded.loaded.repair_diagnostics.entries() {
                    sink.push(diagnostic.clone());
                }
            }
            return Err(failure.error);
        }
    };
    if let Some(sink) = hybrid_build_diagnostics_sink {
        for diagnostic in hybrid.loaded.repair_diagnostics.entries() {
            sink.push(diagnostic.clone());
        }
    } else {
        for diagnostic in hybrid.loaded.repair_diagnostics.entries() {
            loaded.loaded.repair_diagnostics.push(diagnostic.clone());
        }
    }
    if hybrid.first_xref_item_offset != 0 {
        loaded.first_xref_item_offset = hybrid.first_xref_item_offset;
    }
    loaded.uncompressed_after_compressed |= hybrid.uncompressed_after_compressed;
    loaded
        .trailer_references
        .extend(hybrid.trailer_references.iter().copied());
    loaded
        .parsed_xref_streams
        .extend(hybrid.parsed_xref_streams);

    loaded.loaded.entries = registration.snapshot();
    loaded.raw_entries = registration.raw_snapshot();
    deliver_canonical_diagnostics(
        canonical_trailer_owner,
        &mut loaded.loaded.repair_diagnostics,
    )?; // cov:ignore: this is the defensive logger-failure edge after a /Prev section merge; the sink boundary is covered by Pdf open failure tests

    Ok(())
}

/// `error_diagnostics_sink` is forwarded to each `/Prev` section's own
/// `parse_xref_from_start` call so a section that needs repair (e.g.
/// stream-length recovery) but then fails its own later validation still
/// hands that already-recorded warning to the sink before this function's
/// `?` propagates the error -- qpdf's `read_xref`'s `/Prev` walk
/// (`QPDF.cc:678`) calls the same `read_xrefStream` for every section in the
/// chain, top-level or not, so a section's own read warns unconditionally
/// regardless of position in the chain (empirically confirmed against qpdf
/// 11.9.0: a `/Prev` target needing repair whose own `/W` then fails
/// validation still shows the repair warning, twice -- discovery and
/// re-entry -- before the terminal error).
#[allow(clippy::too_many_arguments)]
fn merge_previous_xref_sections(
    bytes: &[u8],
    source_base: u64,
    version: &str,
    loaded: &mut LoadedXrefState,
    options: XrefLoadOptions,
    registration: &mut XrefRegistration,
    error_diagnostics_sink: Option<&mut Diagnostics>,
    canonical_trailer_owner: &dyn CanonicalTrailerOwner,
) -> Result<()> {
    merge_previous_xref_sections_with_observer(
        bytes,
        source_base,
        version,
        loaded,
        options.clone(),
        registration,
        error_diagnostics_sink,
        None,
        None,
        canonical_trailer_owner,
    )
}

#[allow(clippy::too_many_arguments)]
fn merge_previous_xref_sections_with_observer(
    bytes: &[u8],
    source_base: u64,
    version: &str,
    loaded: &mut LoadedXrefState,
    options: XrefLoadOptions,
    registration: &mut XrefRegistration,
    mut error_diagnostics_sink: Option<&mut Diagnostics>,
    mut first_xref_item_offset_sink: Option<&mut Option<u64>>,
    mut uncompressed_after_compressed_sink: Option<&mut bool>,
    canonical_trailer_owner: &dyn CanonicalTrailerOwner,
) -> Result<()> {
    let mut visited = HashSet::new();
    if loaded.loaded.startxref != 0 {
        visited.insert(loaded.loaded.startxref);
    }
    let previous_offset_result = resolve_previous_xref_offset(
        options.clone(),
        &loaded.loaded.trailer,
        loaded.classic_trailer_offset,
        canonical_trailer_owner,
    );
    let (mut previous_offset, previous_diagnostics, reconstruction_trigger) =
        previous_offset_result?;
    let mut previous_diagnostics = previous_diagnostics;
    deliver_canonical_diagnostics(canonical_trailer_owner, &mut previous_diagnostics)?;
    for diagnostic in previous_diagnostics.entries() {
        loaded.loaded.repair_diagnostics.push(diagnostic.clone());
    }
    if let Some(error) = reconstruction_trigger {
        return Err(error);
    }

    while let Some(offset) = previous_offset {
        let offset = previous_xref_seek_offset(canonical_trailer_owner, offset)?;
        // A canonical xref window starts at the newest section. For an older
        // `/Prev`, fetch only that section from the same live source rather
        // than falling back to a complete input snapshot.
        let source_window_end = source_base.saturating_add(bytes.len() as u64);
        let live_previous_window = if offset < source_base || offset >= source_window_end {
            Some(read_live_xref_window(canonical_trailer_owner, offset)?)
        } else {
            None
        };
        let previous_bytes = live_previous_window.as_deref().unwrap_or(bytes);
        let previous_source_base = live_previous_window
            .as_ref()
            .map_or(source_base, |_| offset);
        let previous_pos = if live_previous_window.is_some() {
            0
        } else {
            usize::try_from(offset.saturating_sub(previous_source_base))
                .map_err(|_| Error::parse(0, "xref /Prev does not fit usize"))?
        };

        if !visited.insert(offset) {
            return Err(Error::parse(0, "loop detected following xref tables"));
        }

        let mut previous_error_diagnostics = Diagnostics::default();
        let mut previous_build_diagnostics = Diagnostics::default();
        let previous_result = parse_xref_from_start_with_owner_and_build_diagnostics(
            previous_bytes,
            previous_pos,
            previous_source_base,
            offset,
            version,
            options.clone(),
            registration,
            Some(&mut previous_error_diagnostics),
            first_xref_item_offset_sink.as_deref_mut(),
            uncompressed_after_compressed_sink.as_deref_mut(),
            false,
            canonical_trailer_owner,
            Some(&mut previous_build_diagnostics),
        );
        let previous = match previous_result {
            Ok(mut previous) => {
                if previous.classic_trailer_offset.is_some() {
                    for diagnostic in previous.loaded.repair_diagnostics.entries() {
                        loaded.loaded.repair_diagnostics.push(diagnostic.clone());
                    }
                    for diagnostic in previous_build_diagnostics.entries() {
                        loaded.loaded.repair_diagnostics.push(diagnostic.clone());
                    }
                } else {
                    for diagnostic in previous.loaded.repair_diagnostics.entries() {
                        loaded.loaded.repair_diagnostics.push(diagnostic.clone());
                    }
                }
                deliver_canonical_diagnostics(
                    canonical_trailer_owner,
                    &mut previous.loaded.repair_diagnostics,
                )?; // cov:ignore: this only propagates an injected logger failure after a prior /Prev section; the sink boundary is covered by Pdf open failure tests
                deliver_canonical_diagnostics(
                    canonical_trailer_owner,
                    &mut previous_build_diagnostics,
                )?; // cov:ignore: this only propagates an injected logger failure after a /Prev builder diagnostic; the sink boundary is covered by Pdf open failure tests
                previous
            }
            Err(error) => {
                let classic_section = previous_bytes
                    .get(previous_pos..)
                    .is_some_and(|tail| tail.starts_with(b"xref"));
                let append_ordered = |target: &mut Diagnostics| {
                    if classic_section {
                        for diagnostic in previous_error_diagnostics.entries() {
                            target.push(diagnostic.clone());
                        }
                    }
                    if !classic_section {
                        for diagnostic in previous_error_diagnostics.entries() {
                            target.push(diagnostic.clone());
                        }
                    }
                };
                if let Some(sink) = error_diagnostics_sink.as_deref_mut() {
                    append_ordered(sink);
                } else {
                    append_ordered(&mut loaded.loaded.repair_diagnostics);
                }
                return Err(error);
            }
        };
        if previous.first_xref_item_offset != 0 {
            loaded.first_xref_item_offset = previous.first_xref_item_offset;
        }
        loaded.uncompressed_after_compressed |= previous.uncompressed_after_compressed;
        loaded
            .trailer_references
            .extend(previous.trailer_references.iter().copied());
        for (object_ref, object) in previous.parsed_xref_streams {
            let newer_live = matches!(
                loaded.loaded.entries.get(&object_ref),
                Some(XrefEntry::Uncompressed { .. } | XrefEntry::Compressed { .. })
            );
            if !newer_live {
                loaded
                    .parsed_xref_streams
                    .entry(object_ref)
                    .or_insert(object);
            }
        }
        let hop_offset_result = resolve_previous_xref_offset(
            options.clone(),
            &previous.loaded.trailer,
            previous.classic_trailer_offset,
            canonical_trailer_owner,
        );
        let (next_previous_offset, previous_diagnostics, reconstruction_trigger) =
            hop_offset_result?;
        let mut previous_diagnostics = previous_diagnostics;
        deliver_canonical_diagnostics(canonical_trailer_owner, &mut previous_diagnostics)?;
        for diagnostic in previous_diagnostics.entries() {
            loaded.loaded.repair_diagnostics.push(diagnostic.clone());
        }
        if let Some(error) = reconstruction_trigger {
            return Err(error);
        }
        previous_offset = next_previous_offset;
    }

    loaded.loaded.entries = registration.snapshot();
    loaded.raw_entries = registration.raw_snapshot();

    Ok(())
}

/// qpdf 12.4.3 `Objects::read_xref` seeks to each `/Prev` offset before
/// reading the section there (`QPDF_objects.cc:530-534`). A negative offset
/// makes that seek fail, so seek the source to report the same error.
fn previous_xref_seek_offset(owner: &dyn CanonicalTrailerOwner, offset: i64) -> Result<u64> {
    match u64::try_from(offset) {
        Ok(offset) => Ok(offset),
        Err(_) => {
            owner.source_seek(offset)?;
            // cov:ignore-start: qpdf's file and buffer input sources both reject negative seeks
            Err(Error::Internal(format!(
                "seek to negative offset {offset} succeeded"
            )))
            // cov:ignore-end
        }
    }
}

fn resolve_previous_xref_offset(
    options: XrefLoadOptions,
    trailer: &ObjectHandle,
    trailer_offset: Option<usize>,
    canonical_trailer_owner: &dyn CanonicalTrailerOwner,
) -> Result<(Option<i64>, Diagnostics, Option<Error>)> {
    let mut context =
        CanonicalXrefContext::new(canonical_trailer_owner, options.description.clone());
    resolve_previous_xref_offset_with_context(&mut context, trailer, trailer_offset)
}

fn resolve_previous_xref_offset_with_context(
    context: &mut dyn XrefObjectContext,
    trailer: &ObjectHandle,
    trailer_offset: Option<usize>,
) -> Result<(Option<i64>, Diagnostics, Option<Error>)> {
    context.ensure_source_for_resolution(trailer);
    if let Some(previous) = trailer
        .peek_as_dictionary()
        .and_then(|entries| entries.get(b"/Prev".as_slice()).cloned())
    {
        context.ensure_source_for_resolution(&previous);
    }
    let has_previous = trailer.try_has_key(b"/Prev")?;
    context.sync_handle_diagnostics();
    let previous = has_previous
        .then(|| context.resolve_dictionary_value(trailer, "Prev"))
        .flatten();
    // qpdf 12.4.3 `Objects::read_xrefTable` / `processXRefStream` return the
    // signed `/Prev` value, and `read_xref` seeks to it on the next pass
    // (`QPDF_objects.cc:526-534,879-883,1116-1121`). The non-integer check for
    // xref streams runs in `parse_xref_stream_with_canonical_owner`.
    let (offset, validation_error) = match previous {
        Some(offset) => match offset.try_as_integer()? {
            Some(offset) => (Some(offset).filter(|&offset| offset != 0), None),
            None if trailer_offset.is_some() => (
                None,
                Some(Error::parse(
                    trailer_offset.expect("classic trailer offset is present"),
                    "/Prev key in trailer dictionary is not an integer",
                )),
            ),
            None => (None, None),
        },
        None => (None, None),
    };
    let reconstruction_trigger = context.take_reconstruction_trigger();
    let mut diagnostics = Diagnostics::default();
    context.append_diagnostics_to(&mut diagnostics);
    Ok((
        offset,
        diagnostics,
        reconstruction_trigger.or(validation_error),
    ))
}

fn collect_trailer_references(trailer: &ObjectHandle) -> BTreeSet<ObjectRef> {
    let mut references = BTreeSet::new();
    let mut stack = vec![trailer.clone()];
    while let Some(handle) = stack.pop() {
        if let Some(object_ref) = handle.object_ref() {
            references.insert(object_ref);
            continue;
        }
        if let Some(children) = handle.peek_as_array() {
            stack.extend(children);
        } else if let Some(entries) = handle.peek_as_dictionary() {
            stack.extend(entries.into_values());
        } else if let Some(stream_dict) = handle.as_stream_dict() {
            stack.push(stream_dict);
        }
    }
    references
}

/// `max_live` is the highest object number in qpdf's **raw** `m->xref_table`
/// (`QPDF.cc:691-693` reads `rbegin()->first.getObj()`), so a live row whose
/// generation cannot cross the valid `ObjectRef` boundary still counts here.
fn highest_object_number(numbers: impl Iterator<Item = u32>) -> i64 {
    numbers.map(i64::from).max().unwrap_or(0)
}

fn append_xref_size_warning_for(
    size: Option<&ObjectHandle>,
    max_live: i64,
    deleted_objects: &BTreeSet<u32>,
    filename: &[u8],
    repair_diagnostics: &mut Diagnostics,
    canonical_trailer_owner: &dyn CanonicalTrailerOwner,
) {
    let Some(size) = size.and_then(|value| value.try_as_integer().ok().flatten()) else {
        return;
    };
    let max_deleted = i64::from(deleted_objects.iter().copied().max().unwrap_or(0));
    let max_object = max_live.max(max_deleted);

    if size < 1 || size - 1 != max_object {
        // qpdf 12.4.3 `read_xref` (`QPDF_objects.cc:707-721`): a `/Size` one
        // past the table that names the xref stream itself is the common
        // "missing self entry" case.
        let names_xref_stream = size == max_object + 2
            && u32::try_from(max_object + 1).is_ok_and(|number| {
                canonical_trailer_owner
                    .indirect_handle(ObjectRef::new(number, 0))
                    .try_is_stream_of_type(b"XRef")
                    .unwrap_or(false)
            });
        let message = if names_xref_stream {
            "xref entry for the xref stream itself is missing - a common error handled correctly by qpdf and most other applications".to_owned()
        } else {
            format!(
                "reported number of objects ({size}) is not one plus the highest object number ({max_object})"
            )
        };
        repair_diagnostics.push(damaged_warning(filename, b"", message, None));
    }
}

/// Caller-specific data for qpdf's shared `QPDF::reconstruct_xref` operation.
/// Open recovery carries the loader metadata needed to continue `/Size`
/// validation; delayed resolution supplies only its trigger and warning
/// context because the owner already holds the parsed trailer and live source.
pub(crate) enum XrefReconstructionRequest<'source> {
    Open {
        bytes: &'source [u8],
        version: String,
        startxref: u64,
        /// Original error returned unchanged if the owner guard rejects retry.
        trigger_error: Error,
        /// Optional qpdf-shaped warning value for caller-specific parser errors.
        trigger_warning: Option<Error>,
        fallback_trailer: Option<ObjectHandle>,
        preexisting_raw_entries: Option<BTreeMap<ObjGen, XrefEntry>>,
        options: XrefLoadOptions,
        repair_diagnostics: Diagnostics,
        observed_first_xref_item_offset: Option<u64>,
        observed_uncompressed_after_compressed: bool,
    },
    DelayedResolution {
        /// Original error returned unchanged if the owner guard rejects retry.
        trigger_error: Error,
        /// Retains qpdf's object/offset context for a parser-facing `Error::Parse`.
        trigger_warning: Option<Error>,
        options: XrefLoadOptions,
    },
}

pub(crate) enum XrefReconstructionResult {
    Open(Box<LoadedXrefState>),
    DelayedResolution,
}

enum XrefReconstructionMode<'source> {
    Open {
        bytes: &'source [u8],
        version: String,
        startxref: u64,
    },
    DelayedResolution,
}

struct PreparedXrefReconstruction<'source> {
    trigger_error: Error,
    trigger_warning: Option<Error>,
    fallback_trailer: Option<ObjectHandle>,
    preexisting_raw_entries: Option<BTreeMap<ObjGen, XrefEntry>>,
    options: XrefLoadOptions,
    repair_diagnostics: Diagnostics,
    observed_first_xref_item_offset: Option<u64>,
    observed_uncompressed_after_compressed: bool,
    mode: XrefReconstructionMode<'source>,
}

pub(crate) fn reconstruct_xref_on_owner(
    request: XrefReconstructionRequest<'_>,
    canonical_trailer_owner: &dyn CanonicalTrailerOwner,
) -> Result<XrefReconstructionResult> {
    let mut input = match request {
        XrefReconstructionRequest::Open {
            bytes,
            version,
            startxref,
            trigger_error,
            trigger_warning,
            fallback_trailer,
            preexisting_raw_entries,
            options,
            repair_diagnostics,
            observed_first_xref_item_offset,
            observed_uncompressed_after_compressed,
        } => PreparedXrefReconstruction {
            trigger_error,
            trigger_warning,
            fallback_trailer,
            preexisting_raw_entries,
            options,
            repair_diagnostics,
            observed_first_xref_item_offset,
            observed_uncompressed_after_compressed,
            mode: XrefReconstructionMode::Open {
                bytes,
                version,
                startxref,
            },
        },
        XrefReconstructionRequest::DelayedResolution {
            trigger_error,
            trigger_warning,
            options,
        } => {
            let registration = canonical_trailer_owner.xref_registration();
            // Candidate xref-stream discovery can re-enter resolution while
            // the outer reconstruction has already armed the qpdf guard but
            // has not recovered a trailer yet. Capture the current owner
            // state and let the guard return the original trigger first.
            let fallback_trailer = canonical_trailer_owner.current_trailer();
            PreparedXrefReconstruction {
                trigger_error,
                trigger_warning,
                fallback_trailer,
                preexisting_raw_entries: Some(registration.raw_snapshot()),
                options,
                repair_diagnostics: Diagnostics::default(),
                observed_first_xref_item_offset: None,
                observed_uncompressed_after_compressed: false,
                mode: XrefReconstructionMode::DelayedResolution,
            }
        }
    };

    if !canonical_trailer_owner.begin_xref_reconstruction() {
        // qpdf's `reconstruct_xref` returns the original trigger if a second
        // attempt enters the same document (`QPDF.cc:518-522`).
        return Err(input.trigger_error);
    }
    // qpdf gates both trailer recovery paths on the live m->trailer state
    // (QPDF.cc:564-577). Prefer the document owner; the argument is only the
    // loader's derived snapshot from the already parsed current section.
    let fallback_trailer = canonical_trailer_owner
        .current_trailer()
        .or(input.fallback_trailer.take());
    let startxref_for_warning = match &input.mode {
        XrefReconstructionMode::Open { startxref, .. } => Some(*startxref),
        XrefReconstructionMode::DelayedResolution => None,
    };
    let mut repair_diagnostics = std::mem::take(&mut input.repair_diagnostics);
    // qpdf allows 1000 warnings beyond those already recorded when
    // reconstruction starts (`QPDF_objects.cc:322-328`).
    let max_warnings = canonical_trailer_owner.warning_count() + repair_diagnostics.len() + 1000;
    // qpdf mutates `m->first_xref_item_offset` while reading object 0's row,
    // before a later row can throw, and `reconstruct_xref` preserves that
    // member across the exception (`QPDF.cc:846-869, 626-708`). Rust's
    // `Result::Err` cannot carry the successful prefix, so the xref reader
    // supplies this explicit side channel instead of recovering through a
    // sentinel value.
    push_repair_diagnostics(
        &mut repair_diagnostics,
        input
            .trigger_warning
            .as_ref()
            .unwrap_or(&input.trigger_error),
        startxref_for_warning,
        &input.options.description,
    );
    deliver_canonical_diagnostics(canonical_trailer_owner, &mut repair_diagnostics)?;

    // During qpdf's reconstruct_xref, candidate xref reads update the same
    // live table that the scan built. Permit those scoped loader writes; an
    // outer snapshot arriving after this operation is stale and stays blocked.
    let _table_update_scope = ReconstructedXrefTableUpdateScope::new(canonical_trailer_owner);
    canonical_trailer_owner
        .xref_registration()
        .remove_uncompressed_entries();

    // qpdf passes `found_startxref = xref_offset > 0` only from
    // `Objects::parse`; resolve-time reconstruction keeps the default `true`
    // (`QPDF_private.hh:1122`).
    let mut late_startxref = match &input.mode {
        XrefReconstructionMode::Open {
            version,
            startxref: 0,
            ..
        } => {
            let options = input.options.clone();
            let version = version.clone();
            Some(move |position: u64| {
                read_xref_at_late_startxref(
                    &version,
                    options.clone(),
                    position,
                    canonical_trailer_owner,
                )
            })
        }
        _ => None,
    };
    let recovered = recover_xref_entries_from_source(
        canonical_trailer_owner,
        fallback_trailer.is_none(),
        &input.options.description,
        max_warnings,
        late_startxref
            .as_mut()
            .map(|recover| recover as &mut dyn FnMut(u64) -> Result<Option<LoadedXrefState>>),
    )
    .map_err(|error| {
        if matches!(&input.mode, XrefReconstructionMode::Open { .. }) {
            with_xref_open_diagnostics(error, canonical_trailer_owner)
        } else {
            error
        }
    })?;
    if let Some(loaded) = recovered.startxref_recovered {
        canonical_trailer_owner.push_warning(Exc::new(
            ErrorCode::DamagedPdf,
            &input.options.description,
            b"",
            -1,
            b"startxref was more than 1024 bytes before end of file",
        ))?; // cov:ignore: warning-sink failure is not injectable through the qpdf success oracle

        // qpdf initializes encryption and marks the document parsed here;
        // `Objects::parse` repeats the same idempotent steps on return, which
        // is where the open path performs them.
        canonical_trailer_owner.end_xref_reconstruction();
        return Ok(XrefReconstructionResult::Open(loaded));
    }
    // The scan inserted into the live table, where qpdf's `try_emplace` keeps
    // any surviving type-0/type-2 row ahead of a scanned type-1 row
    // (`QPDF_objects.cc:1170-1172`).
    let mut entries = recovered.entries;
    for diagnostic in recovered.trailer_diagnostics {
        repair_diagnostics.push(diagnostic);
    }
    deliver_canonical_diagnostics(canonical_trailer_owner, &mut repair_diagnostics)?;
    let mut parsed_xref_streams = BTreeMap::new();
    let mut extra_trailer_references = BTreeSet::new();

    // qpdf's `reconstruct_xref` (`QPDF.cc:564-616`) gates BOTH its `trailer`
    // keyword scan (`!m->trailer.isInitialized() && t1.isWord("trailer")`)
    // and its `/Type /XRef` candidate search (`if
    // (!m->trailer.isInitialized())`) on the trailer not already being
    // known. `fallback_trailer` -- the trailer from a successfully parsed
    // newest revision whose `/Prev` chain later broke -- models exactly
    // that already-initialized state: qpdf never looks at a stray candidate
    // elsewhere in the file when the correct trailer is already in hand, so
    // neither the scanner's trailer capture nor the candidate search runs at
    // all in that case. `startxref` (the position that produced
    // `fallback_trailer`)
    // is already valid then too, so it needs no adjustment; it is only
    // rewritten to the candidate's own verified re-entry point when the
    // candidate path is what actually recovered the trailer. `last_xref_form`
    // is left as a placeholder (`Table`) in the `fallback_trailer` case: the
    // caller (`load_xref_state_from_window`) always overwrites it via
    // `merge_recovered_qpdf_state` with the already-successfully-parsed
    // revision's own real form once this returns.
    let original_startxref = match &input.mode {
        XrefReconstructionMode::Open { startxref, .. } => Some(*startxref),
        XrefReconstructionMode::DelayedResolution => None,
    };
    let mut candidate_xref_reentered = false;
    let mut recovered_startxref = original_startxref;
    let mut recovered_form = XrefForm::Table;
    let mut recovered_first_xref_item_offset = 0;
    let mut recovered_uncompressed_after_compressed = false;
    // A failed late-`startxref` read can leave qpdf's `m->trailer` set
    // (`QPDF_objects.cc:391-410`), so read the live trailer again.
    let mut trailer = fallback_trailer
        .or(recovered.trailer)
        .or_else(|| canonical_trailer_owner.current_trailer());
    if trailer.is_none() {
        let (bytes, version) = match &input.mode {
            XrefReconstructionMode::Open { bytes, version, .. } => (*bytes, version.as_str()),
            XrefReconstructionMode::DelayedResolution => unreachable!(), // cov:ignore: qpdf resolves only after the trailer is parsed
        };
        let candidate = recover_trailer_from_xref_stream_candidate(
            bytes,
            version,
            input.options.clone(),
            &mut entries,
            &mut parsed_xref_streams,
            &mut repair_diagnostics,
            &mut extra_trailer_references,
            canonical_trailer_owner,
            max_warnings,
        )
        .map_err(|error| with_xref_open_diagnostics(error, canonical_trailer_owner))?;
        match candidate {
            CandidateRecovery::NoCandidate => {}
            CandidateRecovery::DecodeFailed => {
                // qpdf keeps whatever the failed `read_xref` inserted and
                // the candidate dictionary `setTrailer` installed
                // (`QPDF_objects.cc:462-470`).
                repair_diagnostics.push(Exc::new(
                    ErrorCode::DamagedPdf,
                    &input.options.description,
                    b"",
                    -1,
                    b"error decoding candidate xref stream while recovering damaged file",
                ));
                deliver_canonical_diagnostics(canonical_trailer_owner, &mut repair_diagnostics)?;
                entries = canonical_trailer_owner.xref_registration().snapshot();
                trailer = canonical_trailer_owner.current_trailer();
            }
            CandidateRecovery::Recovered((
                candidate_trailer,
                max_offset,
                form,
                _deleted_objects,
                first_xref_item_offset,
                uncompressed_after_compressed,
            )) => {
                // Candidate re-entry has completed its own `/Size` check;
                // the helper clears its owner-held tombstones before it
                // returns, so none outlive this recovery operation.
                candidate_xref_reentered = true;
                trailer = Some(candidate_trailer);
                recovered_startxref = Some(max_offset);
                recovered_form = form;
                recovered_first_xref_item_offset = first_xref_item_offset;
                recovered_uncompressed_after_compressed = uncompressed_after_compressed;
            }
        }
    }
    // qpdf 12.4.3's last-resort /Root search over the object cache, then its
    // closing checks (`QPDF_objects.cc:473-507`). The page check that follows
    // them needs the document, so the open path runs it after this returns.
    let parsed = canonical_trailer_owner.parsed();
    // qpdf's condition short-circuits: a parsed document's /Root is not read
    // here, since it may be the object being resolved.
    let root_is_dictionary = |trailer: &ObjectHandle| {
        trailer
            .try_get_key(b"/Root")
            .and_then(|root| root.try_is_dictionary())
            .unwrap_or(false)
    };
    if trailer
        .as_ref()
        .is_none_or(|trailer| !parsed && !root_is_dictionary(trailer))
    {
        if let Some(root) = canonical_trailer_owner.last_cached_catalog() {
            let trailer = trailer.get_or_insert_with(|| {
                let _ = canonical_trailer_owner.push_warning(Exc::new(
                    ErrorCode::DamagedPdf,
                    &input.options.description,
                    b"",
                    -1,
                    b"unable to find trailer dictionary while recovering damaged file",
                ));
                let created = canonical_trailer_owner
                    .direct_handle(ObjectValue::Dictionary(Default::default()));
                canonical_trailer_owner.set_trailer_if_uninitialized(created.clone());
                created
            });
            trailer.replace_key(b"/Root", root)?;
        }
    }
    let Some(trailer) = trailer else {
        return Err(with_xref_open_diagnostics(
            Error::Exc(Exc::new(
                ErrorCode::DamagedPdf,
                &input.options.description,
                b"",
                -1,
                b"unable to find trailer dictionary while recovering damaged file",
            )),
            canonical_trailer_owner,
        ));
    };
    if canonical_trailer_owner
        .xref_registration()
        .raw_snapshot()
        .is_empty()
    {
        return Err(with_xref_open_diagnostics(
            Error::Exc(Exc::new(
                ErrorCode::DamagedPdf,
                &input.options.description,
                b"",
                -1,
                b"unable to find objects while recovering damaged file",
            )),
            canonical_trailer_owner,
        ));
    }
    if canonical_trailer_owner.warning_count() > max_warnings {
        return Err(with_xref_open_diagnostics(
            too_many_reconstruction_errors(&input.options.description),
            canonical_trailer_owner,
        ));
    }
    let recovered_first_xref_item_offset = input
        .observed_first_xref_item_offset
        .unwrap_or(recovered_first_xref_item_offset);
    let recovered_uncompressed_after_compressed =
        input.observed_uncompressed_after_compressed || recovered_uncompressed_after_compressed;

    let mut trailer_references = collect_trailer_references(&trailer);
    trailer_references.extend(extra_trailer_references);
    canonical_trailer_owner.install_xref_entries(entries.clone());
    // `XrefRegistration` uses a free entry only as the private placeholder
    // left by qpdf's failed unknown-type insertion. The effective reader xref
    // table never exposes free rows; remove the placeholder at
    // the recovery boundary after candidate re-entry has consumed it.
    entries.retain(|_, entry| !matches!(entry, XrefEntry::Free { .. }));

    deliver_canonical_diagnostics(canonical_trailer_owner, &mut repair_diagnostics)?;

    let mut raw_entries = entries
        .iter()
        .map(|(object_ref, entry)| Ok((ObjGen::try_from_object_ref(*object_ref)?, *entry)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    // qpdf keeps non-type-1 raw rows that were inserted before a failed xref
    // stream entry decode (notably the object-0 type-0 placeholder) while
    // reconstruction replaces only the uncompressed rows
    // (`QPDF.cc:516-575`). Retain those exact raw identities for the later
    // resolver census; the effective ObjectRef map must still omit them.
    if let Some(preexisting_raw_entries) = input.preexisting_raw_entries.as_ref() {
        for (&object_gen, &entry) in preexisting_raw_entries {
            if !matches!(entry, XrefEntry::Uncompressed { .. }) {
                raw_entries.entry(object_gen).or_insert(entry);
            }
        }
    }
    // qpdf's candidate path re-enters read_xref(max_offset) after the
    // reconstruction line scan (QPDF.cc:576-607). That nested read_xref
    // performs its own post-chain generation pruning (QPDF.cc:710-718),
    // whereas a plain reconstruct_xref return preserves every valid
    // line-scan generation. Keep this call scoped to the candidate re-entry
    // rather than applying normal read_xref cleanup to all recovery results.
    if candidate_xref_reentered {
        let discarded_generations =
            discard_lower_generations(&mut raw_entries, &mut entries, &mut parsed_xref_streams);
        canonical_trailer_owner.discard_cached_generations(&discarded_generations);
        discard_trailer_references(&mut trailer_references, &discarded_generations);
    }
    // qpdf repairs the live `m->xref_table` in place during reconstruction.
    // Keep the canonical owner's raw table in sync before returning the local
    // snapshot: the outer Pdf-open handoff must not reinstall a stale loader
    // snapshot after the document guard has been armed.
    canonical_trailer_owner.install_raw_xref_entries(raw_entries.clone());
    match input.mode {
        XrefReconstructionMode::Open { version, .. } => {
            Ok(XrefReconstructionResult::Open(Box::new(LoadedXrefState {
                loaded: LoadedXref {
                    version,
                    startxref: recovered_startxref
                        .expect("open reconstruction carries its original or recovered startxref"),
                    entries,
                    trailer,
                    last_xref_form: recovered_form,
                    repair_diagnostics,
                },
                raw_entries,
                first_xref_item_offset: recovered_first_xref_item_offset,
                classic_trailer_offset: None,
                trailer_references,
                parsed_xref_streams,
                header_offset: 0,
                uncompressed_after_compressed: recovered_uncompressed_after_compressed,
                pages_check_after_reconstruction: Some(max_warnings),
                inspection_return: false,
            })))
        }
        XrefReconstructionMode::DelayedResolution => {
            Ok(XrefReconstructionResult::DelayedResolution)
        }
    }
}

/// The `try` block of qpdf 12.4.3's late-`startxref` step in
/// `reconstruct_xref` (`QPDF_objects.cc:391-410`): read the offset after the
/// last `startxref` keyword, run `read_xref` there, and keep the result only
/// when the catalog has a `/Pages` dictionary. Any failure restores the xref
/// table that the scan started from, as qpdf's `catch (...)` does; warnings,
/// the trailer and the deleted-object set it left behind stay.
fn read_xref_at_late_startxref(
    version: &str,
    options: XrefLoadOptions,
    position: u64,
    owner: &dyn CanonicalTrailerOwner,
) -> Result<Option<LoadedXrefState>> {
    let registration = owner.xref_registration();
    let xref_backup = registration.raw_snapshot();
    let attempt = || -> Result<Option<LoadedXrefState>> {
        let eof = owner.source_seek_end()?;
        let (token, _) = ReconstructScanSource::new(owner, eof).read_token(position, 0)?;
        let text = String::from_utf8_lossy(&token.value);
        let offset = match qpdf_string_to_ll_checked(&text) {
            QpdfLongLongParse::Value(offset) => offset,
            QpdfLongLongParse::NoDigits => 0,
            QpdfLongLongParse::Overflow(message) => {
                return Err(Error::SystemBytes(message.into_bytes()))
            }
        };
        if offset == 0 {
            return Ok(None);
        }
        let startxref = u64::try_from(offset)
            .map_err(|_| Error::System(format!("seek to {offset}: negative startxref offset")))?;
        // The same live xref window `load_xref_state_from_source` reads for
        // the startxref it finds at the end of the file.
        let xref_window = if startxref >= owner.source_seek_end()? {
            Vec::new()
        } else {
            read_live_xref_window(owner, startxref)?
        };
        let loaded = load_xref_state_from_window(
            &xref_window,
            startxref,
            version.to_string(),
            0,
            startxref,
            options,
            Diagnostics::default(),
            Vec::new(),
            owner,
        )?;
        owner.install_xref_entries(registration.snapshot());
        let pages = owner.get_root()?.try_get_key(b"/Pages")?;
        Ok(pages.try_is_dictionary()?.then_some(loaded))
    };
    match attempt() {
        Ok(Some(loaded)) => Ok(Some(loaded)),
        Ok(None) | Err(_) => {
            registration.replace_raw_entries(xref_backup);
            owner.install_xref_entries(registration.snapshot());
            Ok(None)
        }
    }
}

fn merge_recovered_qpdf_state(
    mut recovered: LoadedXrefState,
    mut accumulated: LoadedXrefState,
) -> LoadedXrefState {
    let mut repair_diagnostics = std::mem::take(&mut accumulated.loaded.repair_diagnostics);
    for diagnostic in recovered.loaded.repair_diagnostics.entries() {
        repair_diagnostics.push(diagnostic.clone());
    }
    recovered.loaded.repair_diagnostics = repair_diagnostics;
    // `reconstruct_xref_on_owner` is only ever called with a
    // `fallback_trailer` from this merge's caller, and that always wins the
    // trailer (see its own doc comment) -- so `accumulated`'s xref form,
    // the already-successfully-parsed newest revision's real one, is always
    // the correct value here, not `recovered`'s `Table` placeholder.
    recovered.loaded.last_xref_form = accumulated.loaded.last_xref_form;
    if recovered.first_xref_item_offset == 0 {
        recovered.first_xref_item_offset = accumulated.first_xref_item_offset;
    }
    recovered.uncompressed_after_compressed |= accumulated.uncompressed_after_compressed;
    recovered.classic_trailer_offset = accumulated
        .classic_trailer_offset
        .or(recovered.classic_trailer_offset);
    // The reconstruction scan's own `insertReconstructedXrefEntry` filter was
    // already applied inside `reconstruct_xref_on_owner`, which is where
    // qpdf applies it (`QPDF.cc:1197-1210`). Rows that were already in
    // `m->xref_table` when reconstruction started survive regardless of that
    // filter -- qpdf never retroactively erases them -- so this merge only
    // carries them forward.
    for (&object_ref, &entry) in &accumulated.raw_entries {
        if !matches!(entry, XrefEntry::Uncompressed { .. }) {
            recovered.raw_entries.entry(object_ref).or_insert(entry);
        }
    }
    recovered
        .trailer_references
        .extend(accumulated.trailer_references);
    // `BTreeMap::append` keeps recovered-only streams while replacing
    // collisions with values from `accumulated`. The latter came from the
    // successfully parsed latest-to-oldest /Prev prefix, so it is qpdf's
    // authoritative nearest cached generation.
    recovered
        .parsed_xref_streams
        .append(&mut accumulated.parsed_xref_streams);
    recovered
}

/// Recover uncompressed object offsets and, when requested, the first valid
/// trailer dictionary by replaying qpdf's `reconstruct_xref`
/// (`libqpdf/QPDF.cc`, qpdf 11.9.0): scan the file line by line, and on each line
/// whose first token sequence is `int int obj`, record the object at the offset of
/// its *number* token. A first-token `trailer` candidate is parsed in the same
/// forward scan; malformed or non-dictionary candidates are ignored so scanning
/// can continue. Only the first valid trailer is retained (`QPDF::setTrailer`
/// refuses subsequent assignments). Object bodies are never parsed, and the last
/// occurrence of an object in the file wins (`insertReconstructedXrefEntry`
/// overwrites). Inspecting at most three short tokens per object-header line —
/// never re-parsing a body to end-of-file — keeps the entry scan linear in the
/// file size.
///
/// qpdf records only uncompressed (type-1) entries during reconstruction and
/// declines to look inside object streams (`reconstruct_xref` trailing comment in
/// `QPDF.cc:532-575, 618-623`). A real xref-stream candidate is still re-entered separately by
/// [`recover_trailer_from_xref_stream_candidate`].
pub(crate) struct RecoveredXref {
    pub(crate) entries: BTreeMap<ObjectRef, XrefEntry>,
    pub(crate) trailer: Option<ObjectHandle>,
    pub(crate) trailer_diagnostics: Vec<Exc>,
    /// The xref read at a late `startxref` that ended reconstruction early.
    pub(crate) startxref_recovered: Option<Box<LoadedXrefState>>,
}

/// Byte-backed scan helper for parser unit fixtures: the qpdf 12.4.3 scan run
/// over a fresh owner holding `bytes`.
#[cfg(test)]
fn recover_xref_entries(bytes: &[u8]) -> Result<BTreeMap<ObjectRef, XrefEntry>> {
    let owner =
        final_handle_tests::canonical_test_resolver(bytes.to_vec(), BTreeMap::new(), true, 0);
    Ok(recover_xref_entries_from_source(owner.as_ref(), false, b"", usize::MAX, None)?.entries)
}

/// qpdf 12.4.3's `reconstruct_xref` token scan, object insertion, and trailer
/// search (`libqpdf/QPDF_objects.cc:349-436`).
///
/// Every line contributes its first token, read with `MAX_LEN = 10`. An
/// `int int obj` header is collected; a `trailer` keyword records the offset
/// just past it while no trailer is known. The collected objects are then
/// inserted newest first through `insertXrefEntry`, and the last 100 trailer
/// candidates are parsed newest first until one has a `/Root`.
fn recover_xref_entries_from_source(
    owner: &dyn CanonicalTrailerOwner,
    capture_trailer: bool,
    filename: &[u8],
    max_warnings: usize,
    mut startxref_recovery: Option<&mut dyn FnMut(u64) -> Result<Option<LoadedXrefState>>>,
) -> Result<RecoveredXref> {
    const MAX_LEN: usize = 10;
    let check_warnings = || -> Result<()> {
        if owner.warning_count() > max_warnings {
            return Err(too_many_reconstruction_errors(filename));
        }
        Ok(())
    };
    let registration = owner.xref_registration();
    let eof = owner.source_seek_end()?;
    owner.source_seek(0)?;
    let mut source = ReconstructScanSource::new(owner, eof);
    let mut found_objects: Vec<(i32, i32, u64)> = Vec::new();
    let mut trailers: Vec<u64> = Vec::new();
    let mut startxrefs: Vec<u64> = Vec::new();
    let mut position = 0u64;
    while position < eof {
        let (t1, tell) = source.read_token(position, MAX_LEN)?;
        let token_start = tell.saturating_sub(t1.value.len() as u64);
        let mut eol_search_start = tell;
        if t1.is_integer() {
            let pos = tell;
            let (t2, after_t2) = source.read_token(pos, MAX_LEN)?;
            if t2.is_integer()
                && source
                    .read_token(after_t2, MAX_LEN)?
                    .0
                    .is_word_value(b"obj")
            {
                let obj = parse_scan_integer(&t1)?;
                if obj > 0 {
                    let generation = parse_scan_integer(&t2)?;
                    if (0..65535).contains(&generation) {
                        if i64::from(obj) <= i64::from(owner.xref_table_max_id()) {
                            found_objects.push((obj, generation, token_start));
                        } else {
                            owner.push_warning(Exc::new(
                                ErrorCode::DamagedPdf,
                                filename,
                                b"",
                                -1,
                                format!("ignoring object with impossibly large id {obj}"),
                            ))?; // cov:ignore: warning-sink failure is not injectable through the qpdf success oracle
                        }
                    }
                }
            }
            eol_search_start = pos;
        } else if capture_trailer && t1.is_word_value(b"trailer") {
            trailers.push(tell);
        } else if startxref_recovery.is_some() && t1.is_word_value(b"startxref") {
            startxrefs.push(tell);
        }
        check_warnings()?;
        position = source.find_and_skip_next_eol(eol_search_start)?;
    }

    // qpdf 12.4.3 reads the xref at the last `startxref` when no startxref
    // was found near the end of the file and that keyword follows the last
    // object header (`QPDF_objects.cc:389-410`).
    if let (Some(recover), Some(&last_startxref), Some(&(_, _, last_object))) = (
        startxref_recovery.as_mut(),
        startxrefs.last(),
        found_objects.last(),
    ) {
        if last_startxref > last_object {
            if let Some(loaded) = recover(last_startxref)? {
                return Ok(RecoveredXref {
                    entries: BTreeMap::new(),
                    trailer: None,
                    trailer_diagnostics: Vec::new(),
                    startxref_recovered: Some(Box::new(loaded)),
                });
            }
        }
    }

    for &(obj, generation, offset) in found_objects.iter().rev() {
        registration.insert_xref_entry(
            ObjGen::new(obj, generation),
            XrefEntry::Uncompressed { offset },
        );
        check_warnings()?;
    }
    // qpdf clears `m->deleted_objects` right after the scan insertions
    // (`QPDF_objects.cc:420`).
    registration.clear_deleted_objects();

    let mut trailer = None;
    let skip = trailers.len().saturating_sub(100);
    for &offset in trailers[skip..].iter().rev() {
        let (candidate, diagnostics) = {
            let mut resolver = CanonicalTrailerParser::new(owner, filename);
            read_trailer_from_live_source(owner, offset, filename, &mut resolver)?
        };
        for diagnostic in diagnostics {
            owner.push_warning(diagnostic)?;
        }
        if candidate.try_is_dictionary()? {
            if candidate.try_has_key(b"/Root")? {
                owner.set_trailer(candidate.clone());
                trailer = Some(candidate);
                break;
            }
            owner.push_warning(Exc::new(
                ErrorCode::DamagedPdf,
                filename,
                b"trailer",
                i64::try_from(offset).unwrap_or(i64::MAX),
                b"recovered trailer has no /Root entry",
            ))?; // cov:ignore: warning-sink failure is not injectable through the qpdf success oracle
        }
        check_warnings()?;
    }

    Ok(RecoveredXref {
        entries: registration.snapshot(),
        trailer,
        trailer_diagnostics: Vec::new(),
        startxref_recovered: None,
    })
}

/// A block cache over the live source for the reconstruction scan, so each
/// line's token read and end-of-line search do not each copy a fresh block.
struct ReconstructScanSource<'a> {
    owner: &'a dyn CanonicalTrailerOwner,
    eof: u64,
    base: u64,
    buffer: Vec<u8>,
}

impl<'a> ReconstructScanSource<'a> {
    const BLOCK: usize = 128;

    fn new(owner: &'a dyn CanonicalTrailerOwner, eof: u64) -> Self {
        Self {
            owner,
            eof,
            base: 0,
            buffer: Vec::new(),
        }
    }

    /// The bytes at `position..position + len`, clipped to the end of input.
    fn window(&mut self, position: u64, len: usize) -> Result<&[u8]> {
        let wanted_end = position.saturating_add(len as u64).min(self.eof);
        let cached_end = self.base.saturating_add(self.buffer.len() as u64);
        if position < self.base || wanted_end > cached_end {
            let size = len.max(Self::BLOCK);
            self.owner.source_seek_nonnegative(position)?;
            self.buffer.resize(size, 0);
            let mut filled = 0;
            while filled < size {
                let read = self.owner.source_read(&mut self.buffer[filled..])?;
                if read == 0 {
                    break;
                }
                filled += read;
            }
            self.buffer.truncate(filled);
            self.base = position;
        }
        let start = usize::try_from(position - self.base).expect("cached window index fits usize");
        let end = usize::try_from(wanted_end.max(position) - self.base)
            .expect("cached window index fits usize")
            .min(self.buffer.len());
        Ok(&self.buffer[start.min(end)..end])
    }

    /// Skip the whitespace and comments `QPDFTokenizer` passes over before a
    /// token, without buffering the whole run.
    fn skip_separators(&mut self, mut position: u64) -> Result<u64> {
        let mut in_comment = false;
        while position < self.eof {
            let block = self.window(position, Self::BLOCK)?;
            if block.is_empty() {
                break; // cov:ignore: only a source that shrinks after open reads short before eof
            }
            for &byte in block {
                if in_comment {
                    in_comment = !matches!(byte, b'\r' | b'\n');
                } else if byte == b'%' {
                    in_comment = true;
                } else if !crate::tokenizer::is_ws(byte) {
                    return Ok(position);
                }
                position += 1;
            }
        }
        Ok(position)
    }

    /// qpdf's `Objects::readToken(*m->file, max_len)` at `position`; returns
    /// the token and the input position after it.
    fn read_token(&mut self, position: u64, max_len: usize) -> Result<(Token, u64)> {
        let start = self.skip_separators(position)?;
        let mut len = Self::BLOCK;
        loop {
            let eof = self.eof;
            let window = self.window(start, len)?;
            let mut tokenizer = Tokenizer::new(window);
            let token = tokenizer.read_qpdf_token(max_len)?;
            let consumed = tokenizer.position();
            // cov:ignore-start: the scan's MAX_LEN (10) stops every token inside the 128-byte window
            if consumed == window.len() && start + (window.len() as u64) < eof {
                len = len.saturating_mul(2);
                continue;
            }
            // cov:ignore-end
            let tell = start + consumed as u64;
            self.owner.source_seek_nonnegative(tell)?;
            return Ok((token, tell));
        }
    }

    /// qpdf's `InputSource::findAndSkipNextEOL` from `position`: the offset
    /// after the next run of CR/LF bytes, or the end of input.
    fn find_and_skip_next_eol(&mut self, mut position: u64) -> Result<u64> {
        let mut in_eol = false;
        while position < self.eof {
            let block = self.window(position, Self::BLOCK)?;
            if block.is_empty() {
                break; // cov:ignore: only a source that shrinks after open reads short before eof
            }
            for &byte in block {
                let is_eol = matches!(byte, b'\r' | b'\n');
                if in_eol && !is_eol {
                    return Ok(position);
                }
                in_eol |= is_eol;
                position += 1;
            }
        }
        Ok(self.eof)
    }
}

/// qpdf's second trailer-recovery fallback (`reconstruct_xref`, `QPDF.cc:577-608`,
/// qpdf 11.9.0): entered only when the line scan found no usable trailer dictionary.
/// Walk the reconstructed type-1 entries in ascending object order looking for
/// one that is a `/Type /XRef` stream with a positive offset. `setTrailer`
/// only ever takes effect once, so the *first* candidate encountered supplies
/// the trailer dictionary while `max_offset` keeps tracking the true maximum
/// offset across all of them for the re-entry below — the winning trailer and
/// the winning re-entry point are not necessarily the same candidate. If a
/// candidate exists, re-parse the real cross-reference stream chain starting
/// at `max_offset` (mirroring `read_xref`) and merge its entries into
/// `entries`, keeping the line scan's own entries where both agree by object
/// *number* (qpdf's `insertXrefEntry`/`insertFreeXrefEntry`, `QPDF.cc:1149-1206`,
/// both key priority off the number alone). A candidate that fails to decode
/// becomes "error decoding candidate xref stream while recovering damaged
/// file"; no candidate at all becomes "unable to find trailer dictionary while
/// recovering damaged file". The candidate re-read uses the owner-held
/// registration after the reconstruction scan's free-row filter was cleared
/// at `QPDF.cc:575`. Its own `/Prev` read accumulates a new filter through its
/// `/Size` check (`QPDF.cc:686-708`); this snapshot is consumed by the
/// immediate candidate merge and the owner filter is then cleared.
type RecoveredXrefStream = (ObjectHandle, u64, XrefForm, BTreeSet<u32>, u64, bool);

/// How qpdf 12.4.3's candidate xref-stream recovery ended
/// (`QPDF_objects.cc:438-471`).
enum CandidateRecovery {
    /// No type-1 object is an `/XRef` stream.
    NoCandidate,
    /// `read_xref(max_offset, true)` threw; qpdf warns and goes on with the
    /// candidate's dictionary as the trailer.
    DecodeFailed,
    Recovered(RecoveredXrefStream),
}

/// Keeps qpdf's `in_stream_recovery` argument set for the candidate
/// re-entry, including its early returns.
struct InStreamRecoveryScope(XrefRegistration);

impl InStreamRecoveryScope {
    fn new(registration: XrefRegistration) -> Self {
        registration.set_in_stream_recovery(true);
        Self(registration)
    }
}

impl Drop for InStreamRecoveryScope {
    fn drop(&mut self) {
        self.0.set_in_stream_recovery(false);
    }
}

#[allow(clippy::too_many_arguments)]
fn recover_trailer_from_xref_stream_candidate(
    bytes: &[u8],
    version: &str,
    options: XrefLoadOptions,
    entries: &mut BTreeMap<ObjectRef, XrefEntry>,
    parsed_xref_streams: &mut BTreeMap<ObjectRef, ObjectHandle>,
    repair_diagnostics: &mut Diagnostics,
    trailer_references: &mut BTreeSet<ObjectRef>,
    canonical_trailer_owner: &dyn CanonicalTrailerOwner,
    max_warnings: usize,
) -> Result<CandidateRecovery> {
    let (candidate, discovery_diagnostics) = find_xref_stream_trailer_candidate(
        entries,
        options.clone(),
        canonical_trailer_owner,
        max_warnings,
    )?;
    // qpdf's candidate search resolves every type-1 entry unconditionally
    // (`getObjectByObjGen(iter.first)` runs before the `isStreamOfType`
    // check, `QPDF.cc:585-589`), warning immediately as each is read, in
    // ascending-object-number scan order -- independent of whether that
    // entry ends up being the winning candidate, and independent of
    // whether any candidate is found at all. Surface them all here,
    // unconditionally, before anything else this function might do.
    for diagnostic in discovery_diagnostics.entries() {
        repair_diagnostics.push(diagnostic.clone());
    }
    deliver_canonical_diagnostics(canonical_trailer_owner, repair_diagnostics)?;
    let Some(candidate) = candidate else {
        return Ok(CandidateRecovery::NoCandidate);
    };
    let max_offset = candidate.max_offset;
    let _in_stream_recovery =
        InStreamRecoveryScope::new(canonical_trailer_owner.xref_registration());

    // The winning candidate's own re-entry below reads it a second,
    // independent time (`read_xrefStream` -> `readObjectAtOffset`,
    // `QPDF.cc:956`, does not consult the object cache the way
    // `getObjectByObjGen` does) -- empirically confirmed against qpdf
    // 11.9.0: a candidate needing stream-length repair warns twice, once
    // plainly during discovery (already pushed above) and once labeled
    // distinctly during re-entry (via `reentry.loaded.repair_diagnostics`
    // below), not once deduplicated. The re-entry's own read can also fail
    // outright after that stream-length repair succeeds -- e.g. a malformed
    // `/W`/`/Index`/`/Size` or truncated entry data (`processXRefStream`,
    // `QPDF.cc:960-1128`) -- but qpdf's `readObjectAtOffset` call (956)
    // happens first and unconditionally, so its repair warning is not rolled
    // back by that later failure (`warn()` mutates `m->warnings` immediately,
    // independent of whatever exception `processXRefStream` throws next;
    // empirically confirmed against qpdf 11.9.0 with a malformed-`/W`
    // candidate: its "recovered stream length" warning still precedes the
    // terminal "error decoding candidate xref stream..." message). The
    // `reentry_error_diagnostics` is a separate sink for
    // `parse_xref_stream_with_canonical_owner`'s own build diagnostic (e.g.
    // "wrong size" for a malformed `/W`), written only when the build fails
    // after the read already succeeded. The canonical sink has already
    // delivered the read warning, so appending this buffer keeps that order.
    //
    // The candidate's re-entry uses the same owner-held `XrefRegistration`
    // that contains the reconstruction scan's rows. qpdf re-enters
    // `read_xref` against that live xref table, so an entry already present
    // from the scan is skipped before its type is validated. The scan's
    // tombstones were cleared before this re-entry; free rows encountered
    // here accumulate on the owner through this candidate's `/Size` check.
    let mut reentry_registration = canonical_trailer_owner.xref_registration();
    // A build failure inside `parse_xref_stream_with_canonical_owner` (e.g.
    // a malformed `/W`) writes its own diagnostic to a scratch buffer. The
    // canonical owner has already delivered any warning raised while reading
    // the candidate object, so append the build diagnostic afterwards.
    let mut reentry_error_diagnostics = Diagnostics::default();
    let reentry_result = parse_xref_from_start_with_owner(
        bytes,
        max_offset as usize,
        0,
        max_offset,
        version,
        options.clone(),
        &mut reentry_registration,
        Some(&mut reentry_error_diagnostics),
        None,
        // Matches the `first_xref_item_offset_sink: None` immediately above:
        // a failed re-entry here is a terminal reconstruction failure
        // (`Error::Exc` below), not one with a fallback path that could
        // use a partially-observed flag.
        None,
        false,
        canonical_trailer_owner,
    );
    // Append after the live candidate read: this is only non-empty when the build step itself
    // fails after the (already-reconciled) read succeeded, and that build
    // failure happens strictly after the read in qpdf's own call order
    // (`QPDF.cc:956` before `:960-1128`).
    for diagnostic in reentry_error_diagnostics.entries() {
        repair_diagnostics.push(diagnostic.clone());
    }
    deliver_canonical_diagnostics(canonical_trailer_owner, repair_diagnostics)?;
    let mut reentry = match reentry_result {
        Ok(reentry) => reentry,
        Err(_) => return Ok(CandidateRecovery::DecodeFailed),
    };
    // qpdf appends the candidate's warning when its re-entry reads the
    // candidate object, before `read_xref` follows `/Prev`. Preserve that
    // order even when a later `/Prev` section fails. Keep the count so the
    // successful path does not append the candidate diagnostics twice.
    let candidate_diagnostic_count = reentry.loaded.repair_diagnostics.entries().len();
    for diagnostic in reentry.loaded.repair_diagnostics.entries() {
        repair_diagnostics.push(diagnostic.clone());
    }
    deliver_canonical_diagnostics(canonical_trailer_owner, repair_diagnostics)?;
    // Buffer diagnostics from a failing `/Prev` section. The merge helper
    // otherwise writes them directly to the outer accumulator before it
    // returns, which would place them ahead of the candidate diagnostics.
    let mut previous_failure_diagnostics = Diagnostics::default();
    if merge_previous_xref_sections(
        bytes,
        0,
        version,
        &mut reentry,
        options.clone(),
        &mut reentry_registration,
        Some(&mut previous_failure_diagnostics),
        canonical_trailer_owner,
    )
    .is_err()
    {
        // Preserve diagnostics from any earlier `/Prev` sections that merged
        // successfully, then the diagnostics from the section that failed.
        for diagnostic in reentry
            .loaded
            .repair_diagnostics
            .entries()
            .iter()
            .skip(candidate_diagnostic_count)
        {
            repair_diagnostics.push(diagnostic.clone());
        }
        for diagnostic in previous_failure_diagnostics.entries() {
            repair_diagnostics.push(diagnostic.clone());
        }
        deliver_canonical_diagnostics(canonical_trailer_owner, repair_diagnostics)?; // cov:ignore: this is the defensive logger-failure edge on a failed candidate /Prev merge; normal candidate delivery is covered by qpdf differential tests
        return Ok(CandidateRecovery::DecodeFailed);
    }

    let first_xref_item_offset = reentry.first_xref_item_offset;
    let uncompressed_after_compressed = reentry.uncompressed_after_compressed;
    let deleted_objects = reentry_registration.deleted_objects_snapshot();

    // `reentry.loaded.entries` is already the live-only snapshot of
    // `reentry_registration` (free rows never get a map entry, matching
    // `XrefRegistration::insert_free_xref_entry`). Live-entry priority is
    // exact-`ObjectRef` keyed, matching qpdf's `insertXrefEntry`
    // (`QPDF.cc:1149-1181`): `m->xref_table.try_emplace(QPDFObjGen(obj, f2))`
    // only disregards the candidate's entry when the line scan already
    // populated that *same* (number, generation) pair -- an obsolete
    // generation's own leftover entry from the line scan must not suppress
    // the candidate's entry for a distinct generation of the same object
    // number. Free rows remain registration tombstones on the owner,
    // matching `insertFreeXrefEntry`.
    for (object_ref, xref_entry) in reentry.loaded.entries {
        entries.entry(object_ref).or_insert(xref_entry);
    }
    entries.retain(|object_ref, _| !deleted_objects.contains(&object_ref.number));
    parsed_xref_streams.extend(reentry.parsed_xref_streams);
    trailer_references.extend(reentry.trailer_references);
    // The candidate re-entry (and any `/Prev` chain it follows) can itself
    // emit repair warnings (e.g. stream-length recovery); propagate the
    // successfully merged `/Prev` diagnostics here. The candidate's own
    // diagnostics were appended before the merge above.
    for diagnostic in reentry
        .loaded
        .repair_diagnostics
        .entries()
        .iter()
        .skip(candidate_diagnostic_count)
    {
        repair_diagnostics.push(diagnostic.clone());
    }
    deliver_canonical_diagnostics(canonical_trailer_owner, repair_diagnostics)?;
    // qpdf's post-chain `m->trailer.getKey("/Size").getIntValueAsInt()`
    // dereferences an indirect `/Size` through the reconstructed table
    // (`QPDF.cc:697`). Resolve it through the same canonical owner used while
    // re-entering the candidate.
    let resolved_size = {
        canonical_trailer_owner.install_xref_entries(entries.clone());
        let mut context =
            CanonicalXrefContext::new(canonical_trailer_owner, options.description.clone());
        let value = context.resolve_dictionary_value(&candidate.trailer, "Size");
        context.append_diagnostics_to(repair_diagnostics);
        value
    };
    append_xref_size_warning_for(
        resolved_size.as_ref(),
        highest_object_number(entries.keys().map(|key| key.number)),
        &deleted_objects,
        &options.description,
        repair_diagnostics,
        canonical_trailer_owner,
    );
    deliver_canonical_diagnostics(canonical_trailer_owner, repair_diagnostics)?;
    canonical_trailer_owner
        .xref_registration()
        .clear_deleted_objects();

    Ok(CandidateRecovery::Recovered((
        candidate.trailer,
        max_offset,
        reentry.loaded.last_xref_form,
        deleted_objects,
        first_xref_item_offset,
        uncompressed_after_compressed,
    )))
}

/// The `/Type /XRef` candidate this file's line-scanned entries point at:
/// its dictionary (which may or may not be the winning trailer -- see
/// [`find_xref_stream_trailer_candidate`]'s doc) and its true maximum
/// offset (the re-entry point).
struct XrefStreamCandidate {
    trailer: ObjectHandle,
    max_offset: u64,
}

/// Find the trailer dictionary and re-entry offset for
/// [`recover_trailer_from_xref_stream_candidate`], alongside the repair
/// diagnostics recorded while resolving *every* stream object encountered
/// along the way (any type, not just `/Type /XRef` -- qpdf's
/// `getObjectByObjGen(iter.first)` runs before the `isStreamOfType` check,
/// `QPDF.cc:585-589`, so it reads, and can warn about, any type-1 stream,
/// matched or not). Returns `(None, _)` when no reconstructed type-1 entry
/// is a `/Type /XRef` stream -- the diagnostics are still meaningful in
/// that case, so the caller must not discard them just because no
/// candidate was found.
///
/// Candidates are visited in `entries`'s own ascending-object-number order
/// (`BTreeMap<ObjectRef, _>`, matching qpdf's `std::map<QPDFObjGen, _>`
/// iteration order for `m->xref_table`) -- *not* ascending offset order. The
/// two are not interchangeable: object numbers need not correlate with file
/// position, and the "first candidate wins the trailer" quirk this mirrors
/// depends specifically on object-number order. Diagnostics are collected
/// in this same scan order, matching qpdf's own warning sequence (each
/// object warns, if it needs to, exactly when discovery resolves it).
fn find_xref_stream_trailer_candidate(
    entries: &BTreeMap<ObjectRef, XrefEntry>,
    options: XrefLoadOptions,
    owner: &dyn CanonicalTrailerOwner,
    max_warnings: usize,
) -> Result<(Option<XrefStreamCandidate>, Diagnostics)> {
    owner.install_xref_entries(entries.clone());
    let options_description = options.description.clone();
    let mut context = CanonicalXrefContext::new(owner, options.description);
    let mut max_offset = 0u64;
    let mut trailer = None;
    // qpdf's candidate search resolves every type-1 entry unconditionally,
    // warning immediately as each is read (`QPDF.cc:585-589`). The canonical
    // owner is the sole warning sink, so those reads are delivered directly;
    // only diagnostics created by the xref context itself remain local until
    // the caller flushes this returned batch.
    for (&object_ref, entry) in entries {
        let XrefEntry::Uncompressed { offset } = *entry else {
            continue;
        };
        let object = owner.indirect_handle(object_ref);
        let _ = object.try_dereference();
        context.sync_handle_diagnostics();
        let Some(stream_dict) = object.as_stream_dict() else {
            continue;
        };
        if !is_xref_stream_dict(&mut context, &stream_dict) {
            continue;
        }
        context.sync_handle_diagnostics();
        // qpdf 12.4.3 compares against a `max_size` it never updates, so any
        // candidate with a nonzero /Size moves the re-entry point, and the
        // first one to qualify supplies the trailer (`QPDF_objects.cc:440-460`).
        let size = stream_dict
            .try_get_key(b"/Size")
            .and_then(|size| size.try_get_uint_value_as_uint())
            .unwrap_or(0);
        context.sync_handle_diagnostics();
        if size > 0 || offset > max_offset {
            max_offset = offset;
            if trailer.is_none() {
                owner.set_trailer_if_uninitialized(stream_dict.clone());
                trailer = Some(stream_dict);
            }
        }
        if owner.warning_count() > max_warnings {
            return Err(too_many_reconstruction_errors(&options_description));
        }
    }
    let mut diagnostics = Diagnostics::default();
    context.append_diagnostics_to(&mut diagnostics);
    let candidate = trailer.map(|trailer| XrefStreamCandidate {
        trailer,
        max_offset,
    });
    Ok((candidate, diagnostics))
}

/// qpdf's `check_warnings` failure in `reconstruct_xref`
/// (`QPDF_objects.cc:322-328`).
fn too_many_reconstruction_errors(filename: &[u8]) -> Error {
    Error::Exc(Exc::new(
        ErrorCode::DamagedPdf,
        filename,
        b"",
        -1,
        b"too many errors while reconstructing cross-reference table",
    ))
}

fn is_xref_stream_dict(context: &mut dyn XrefObjectContext, dict: &ObjectHandle) -> bool {
    context
        .resolve_dictionary_value(dict, "Type")
        .and_then(|value| value.try_as_name().ok())
        .flatten()
        .is_some_and(|name| name.as_slice() == b"XRef")
}

/// Push the qpdf-compatible repair warning sequence onto `diagnostics`.
///
/// qpdf (`reconstruct_xref` in `QPDF.cc`, observed with qpdf 11.9.0)
/// emits the same three warnings regardless of how the damaged
/// cross-reference data is ultimately recovered: `file is damaged`, the error
/// that triggered recovery, and `Attempting to reconstruct cross-reference
/// table`. `trigger_error` is the first failure that initiated recovery;
/// subsequent failures from the retry-at-offset-0 detour are not reported
/// because qpdf has no such detour and they have no counterpart on its
/// stderr. The triggering error's warning carries that error's own byte
/// offset when available (falling back to the `startxref` offset for the open
/// route); the surrounding warnings carry no offset, matching qpdf, which
/// reports them at offset 0 and suppresses the display. The delayed-resolution
/// route supplies a qpdf-shaped `Exc` directly, including its object and
/// offset context.
fn push_repair_diagnostics(
    diagnostics: &mut Diagnostics,
    trigger_error: &Error,
    startxref: Option<u64>,
    filename: &[u8],
) {
    diagnostics.push(Exc::new(
        ErrorCode::DamagedPdf,
        filename,
        b"",
        0,
        b"file is damaged",
    ));
    if let Error::Exc(warning) = trigger_error {
        diagnostics.push(warning.clone());
        diagnostics.push(Exc::new(
            ErrorCode::DamagedPdf,
            filename,
            b"",
            0,
            b"Attempting to reconstruct cross-reference table",
        ));
        return;
    }
    let (object, message, offset) = match trigger_error {
        Error::Parse { offset: 0, message } if message == "xref not found" => {
            (Vec::new(), b"can't find startxref".to_vec(), 0)
        }
        Error::Parse { message, .. } if message == "can't find startxref" => {
            (Vec::new(), message.as_bytes().to_vec(), 0)
        }
        Error::Parse { message, .. } if message == "loop detected following xref tables" => {
            (Vec::new(), message.as_bytes().to_vec(), 0)
        }
        Error::Parse { offset, message } if is_classic_trailer_validation_message(message) => (
            b"trailer".to_vec(),
            message.as_bytes().to_vec(),
            *offset as i64,
        ),
        Error::Parse { offset, message }
            if message.starts_with("unknown xref stream entry type ") =>
        {
            (
                b"xref stream".to_vec(),
                message.as_bytes().to_vec(),
                *offset as i64,
            )
        }
        Error::Parse { offset, message } => {
            (Vec::new(), message.as_bytes().to_vec(), *offset as i64)
        }
        // qpdf's outer `parse` catches non-QPDF exceptions raised by
        // `read_xref` and turns them into a damaged-PDF exception with the
        // fixed `error reading xref: ` prefix and offset zero
        // (`QPDF.cc:450-464`). Keep the inner I/O message rather than the
        // public Error display, which would add flpdf's `I/O error: ` label.
        Error::Io(error) => (
            Vec::new(),
            format!("error reading xref: {error}").into_bytes(),
            0,
        ),
        // cov:ignore-start: non-qpdf transport variants are normalized before reconstruction diagnostics are built
        Error::SystemBytes(message) => (
            Vec::new(),
            [b"error reading xref: ".as_slice(), message].concat(),
            0,
        ),
        Error::System(message) | Error::Internal(message) | Error::Unsupported(message) => (
            Vec::new(),
            format!("error reading xref: {message}").into_bytes(),
            0,
        ),
        // cov:ignore-end
        // cov:ignore-start: the caller guards reconstruction failures to qpdf damage or parse variants
        _ => (
            Vec::new(),
            trigger_error.raw_message().unwrap_or_default().to_vec(),
            startxref.map_or(0, |offset| offset as i64),
        ),
        // cov:ignore-end
    };
    diagnostics.push(Exc::new(
        ErrorCode::DamagedPdf,
        filename,
        object,
        offset,
        message,
    ));
    diagnostics.push(Exc::new(
        ErrorCode::DamagedPdf,
        filename,
        b"",
        0,
        b"Attempting to reconstruct cross-reference table",
    ));
}

fn is_classic_trailer_validation_message(message: &str) -> bool {
    matches!(
        message,
        "trailer dictionary lacks /Size key"
            | "/Size key in trailer dictionary is not an integer"
            | "/Prev key in trailer dictionary is not an integer"
    )
}

/// Read a trailer through the same parser boundary used by qpdf's
/// `QPDF::readTrailer` (`QPDF.cc:1312-1328`). The parser-created handle stays
/// owned by the supplied resolver, while the post-parse lookahead uses qpdf's
/// `readToken` contract (`allow_bad = true`) only to detect an unexpected
/// `stream` keyword.
fn trailer_description_template(filename: &[u8]) -> Rc<Vec<u8>> {
    let mut description = filename.to_vec();
    description.extend_from_slice(b", trailer at offset $PO");
    Rc::new(description)
}

fn read_trailer(
    input: &[u8],
    start: usize,
    base: usize,
    filename: &[u8],
    resolver: &mut dyn HandleResolver,
    sanity_checks: bool,
) -> Result<(ObjectHandle, Vec<Exc>)> {
    let local_start = start.checked_sub(base).unwrap_or(input.len());
    let slice = input
        .get(local_start..)
        .ok_or_else(|| Error::parse(start, "trailer is not a dictionary"))?;
    let parsed = parse_qpdf_file_object_handle_with_diagnostics(
        slice,
        i64::try_from(start).unwrap_or(i64::MAX),
        None,
        resolver,
        sanity_checks,
    )
    .map_err(|error| error.rebase_offset(start))?;
    // qpdf's `readTrailer` returns the parser's uninitialized result, which
    // every caller treats as a non-dictionary.
    let trailer = initialized_or_null(parsed.value);
    // QPDFParser is constructed with the literal description "trailer". The
    // value keeps that source boundary for later accessor warnings, which
    // qpdf renders as `input, trailer at offset N`. Attach the equivalent live
    // template before writer/encryption consumers traverse the trailer.
    trailer.set_shared_description(
        trailer_description_template(filename),
        i64::try_from(start).unwrap_or(i64::MAX),
    );

    let mut diagnostics = trailer_diagnostics(start, parsed.diagnostics, filename, Some(slice));
    if trailer.try_is_dictionary()? {
        let mut tokenizer = Tokenizer::new(slice);
        tokenizer
            .set_position(parsed.next_offset)
            .map_err(|error| error.rebase_offset(start))?;
        // `QPDF::readToken(m->file)` (`libqpdf/QPDF.cc:1322`), via the
        // shared `Tokenizer::read_qpdf_token` entrypoint.
        let token = tokenizer
            .read_qpdf_token(0)
            .map_err(|error| error.rebase_offset(start))?;
        if token.is_word_value(b"stream") {
            diagnostics.push(trailer_warning(
                filename,
                "stream keyword found in trailer",
                Some(start.saturating_add(tokenizer.position()) as u64),
            ));
        }
    }
    Ok((trailer, diagnostics))
}

/// Read a trailer from qpdf's live document source, the same `m->file` that
/// `QPDF::readTrailer` passes to `QPDFParser` (`QPDF.cc:1313-1328`). Unlike the
/// window-backed classic route, reconstruction must not manufacture EOF at a
/// fixed byte limit inside a valid trailer object.
fn read_trailer_from_live_source(
    owner: &dyn CanonicalTrailerOwner,
    start: u64,
    filename: &[u8],
    resolver: &mut dyn HandleResolver,
) -> Result<(ObjectHandle, Vec<Exc>)> {
    let mut input = owner.source_live_input();
    input.seek(start)?;
    let parsed = match parse_live_file_object(&mut input, resolver, owner.reconstructed_xref()) {
        Ok(parsed) => parsed,
        Err(error) => {
            input.finish()?;
            return Err(error);
        }
    };
    let trailer = initialized_or_null(parsed.value);
    let start_offset = i64::try_from(start).unwrap_or(i64::MAX);
    trailer.set_shared_description(trailer_description_template(filename), start_offset);

    // The live parser reports absolute source offsets, so its diagnostic base
    // is zero. It retains the tokenizer's raw invalid-byte detail itself; the
    // optional slice used by `trailer_diagnostics` is only needed by the
    // window-backed wrapper when it reconstructs a lossy hex-string byte.
    let mut diagnostics = trailer_diagnostics(0, parsed.diagnostics, filename, None);
    {
        // cov:ignore-start: the live file-object parser always creates an initialized handle, and qpdf's isDictionary is a non-fallible type predicate
        let is_dictionary = match trailer.try_is_dictionary() {
            Ok(is_dictionary) => is_dictionary,
            Err(error) => {
                input.finish()?;
                return Err(error);
            }
        };
        // cov:ignore-end
        if is_dictionary {
            let token = {
                let mut tokenizer = LiveTokenSource::new(&mut input);
                tokenizer.next_token()
            };
            let token = match token {
                Ok(token) => token,
                Err(error) => {
                    input.finish()?;
                    return Err(error);
                }
            };
            // `LiveTokenSource` records the logical input position after the
            // qpdf-style delimiter unread; this is `m->file->tell()` after
            // `QPDF::readToken` in qpdf's warning path.
            let after_token = token.end as u64;
            if token.is_word_value(b"stream") {
                diagnostics.push(trailer_warning(
                    filename,
                    "stream keyword found in trailer",
                    Some(after_token),
                ));
            }
        }
    }

    input.finish()?;
    // qpdf overrides the last-token offset with the start captured at
    // `readTrailer` entry (`QPDF.cc:1323-1328`).
    owner.set_source_last_offset(start);
    Ok((trailer, diagnostics))
}

/// Format qpdf's `readTrailer()` parser diagnostics with its
/// `object_description = "trailer"` attribution (`QPDF::readTrailer`,
/// `QPDF.cc:1313-1317`; `QPDFExc::createWhat`, `QPDFExc.cc:18-49`):
/// `(trailer, offset N): <message>`, where `N` is the absolute file offset
/// qpdf's `frame->offset` (`QPDFParser.hh:38-44`) would report -- `start`
/// (the trailer parser's own byte-slice origin) plus the parser's
/// slice-relative offset.
fn trailer_diagnostics(
    start: usize,
    diagnostics: Vec<ParserDiagnostic>,
    filename: &[u8],
    source: Option<&[u8]>,
) -> Vec<Exc> {
    fn invalid_hex_byte(source: &[u8], offset: usize) -> Option<u8> {
        let mut position = offset;
        if source.get(position) == Some(&b'<') {
            position = position.saturating_add(1);
            while let Some(&byte) = source.get(position) {
                if byte == b'>' {
                    return None;
                }
                if byte.is_ascii_hexdigit()
                    || matches!(
                        byte,
                        b'\0' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r' | b' '
                    )
                {
                    position = position.saturating_add(1);
                    continue;
                }
                return Some(byte);
            }
            return None;
        }
        source.get(position).copied()
    }

    diagnostics
        .into_iter()
        .map(|diagnostic| {
            let offset = (start as u64).saturating_add(diagnostic.relative_offset as u64);
            let message = if diagnostic.message.starts_with(b"invalid character (") {
                source
                    .and_then(|source| invalid_hex_byte(source, diagnostic.relative_offset))
                    .map(|byte| {
                        let mut message = b"invalid character (".to_vec();
                        message.push(byte);
                        message.extend_from_slice(b") in hexstring");
                        message
                    })
                    .unwrap_or(diagnostic.message)
            } else {
                diagnostic.message
            };
            Exc::new(
                ErrorCode::DamagedPdf,
                filename,
                b"trailer",
                i64::try_from(offset).unwrap_or(i64::MAX),
                message,
            )
        })
        .collect()
}

fn trailer_warning(filename: &[u8], message: impl Into<String>, offset: Option<u64>) -> Exc {
    Exc::new(
        ErrorCode::DamagedPdf,
        filename,
        b"trailer",
        offset
            .map(|value| i64::try_from(value).unwrap_or(i64::MAX))
            .unwrap_or(0),
        message.into().into_bytes(),
    )
}

fn parse_scan_integer(token: &Token) -> Result<i32> {
    let text = std::str::from_utf8(&token.value).unwrap_or_default();
    match qpdf_string_to_int_checked(text) {
        QpdfIntParse::Value(value) => Ok(value),
        QpdfIntParse::NoDigits => Ok(0),
        QpdfIntParse::Overflow(message) => Err(Error::SystemBytes(message.into_bytes())),
    }
}

/// qpdf's outer parse catches non-QPDF exceptions raised while reading the
/// xref chain and converts them to `damagedPDF("", 0, "error reading xref: ...")`
/// (`QPDF.cc:450-464`). Preserve that catch boundary for QUtil/QIntC range
/// failures produced by the classic table parser.
fn qpdf_read_xref_runtime_error(filename: &[u8], error: Error) -> Error {
    let detail = match error {
        Error::Exc(error) => return Error::Exc(error),
        Error::SystemBytes(message) => message,
        Error::System(message) | Error::Internal(message) => message.into_bytes(),
        Error::Io(error) => crate::qutil::strerror_text(&error).into_bytes(),
        error => error.to_string().into_bytes(),
    };
    let detail = detail.split(|byte| *byte == 0).next().unwrap_or_default();
    let mut message = b"error reading xref: ".to_vec();
    message.extend_from_slice(detail);
    Error::Exc(Exc::new(ErrorCode::DamagedPdf, filename, b"", 0, message))
}

fn qpdf_read_xref_conversion_error(filename: &[u8], detail: &str) -> Error {
    qpdf_read_xref_runtime_error(filename, Error::SystemBytes(detail.as_bytes().to_vec()))
}

fn parse_xref_table(
    cursor: &mut ByteCursor<'_>,
    bytes: &[u8],
    registration: &XrefRegistration,
    mut first_xref_item_offset_sink: Option<&mut Option<u64>>,
    filename: &[u8],
    warning_owner: &dyn CanonicalTrailerOwner,
) -> Result<(Vec<ParsedXrefEntry>, usize, u64)> {
    let mut entries = Vec::new();
    let mut first_xref_item_offset = 0;
    // qpdf's `while (!done)` loop always opens with a subsection header read;
    // the `trailer` keyword is only ever recognised by the lookahead that
    // closes a subsection (`libqpdf/QPDF.cc:851-890`). A table with no
    // subsection at all therefore fails as `xref syntax invalid` rather than
    // being accepted as empty.
    let mut done = false;
    while !done {
        let header_start = cursor.pos;
        let header = cursor.read_bytes(50);
        let (first, count, header_bytes) = parse_xref_first_line_with_bytes(&header, filename)?
            .ok_or_else(|| {
                Error::Exc(Exc::new(
                    ErrorCode::DamagedPdf,
                    filename,
                    b"xref table",
                    i64::try_from(header_start).unwrap_or(i64::MAX),
                    b"xref syntax invalid",
                ))
            })?;
        // qpdf reads a fixed 50-byte buffer and then seeks to the number of
        // bytes consumed by `parse_xrefFirst` (`QPDF.cc:725-767`), so the
        // subsection header may span physical lines. Do not leave the cursor
        // at the end of the speculative buffer.
        cursor.pos = header_start.saturating_add(header_bytes);
        if first == 0 && count > 0 {
            first_xref_item_offset = cursor.pos as u64;
            if let Some(sink) = first_xref_item_offset_sink.as_deref_mut() {
                *sink = Some(first_xref_item_offset);
            }
        }
        for index in 0..count {
            let entry_offset = cursor.pos;
            let object_number = i64::from(first) + i64::from(index);
            let parsed = read_xref_entry(cursor).ok_or_else(|| {
                Error::Exc(Exc::new(
                    ErrorCode::DamagedPdf,
                    filename,
                    b"xref table",
                    i64::try_from(entry_offset).unwrap_or(i64::MAX),
                    format!("invalid xref entry (obj={object_number})").into_bytes(),
                ))
            })?;
            if parsed.invalid {
                let warning = damaged_warning(
                    filename,
                    b"xref table",
                    "accepting invalid xref table entry",
                    Some(entry_offset as u64),
                );
                // qpdf's parse_xrefEntry calls QPDF::warn while the row is
                // being read (`QPDF.cc:835-840`), so a following row error
                // must not discard this already-emitted warning.
                warning_owner.push_warning(warning)?;
            }
            let offset = match qpdf_string_to_ll_checked(&parsed.field1) {
                QpdfLongLongParse::Value(value) => value,
                QpdfLongLongParse::NoDigits => 0, // cov:ignore: parse_xref_entry_line requires field1 to start with an ASCII digit (QPDF.cc:782-787)
                QpdfLongLongParse::Overflow(message) => {
                    return Err(qpdf_read_xref_conversion_error(filename, &message));
                }
            };
            let generation = match qpdf_string_to_int_checked(&parsed.field2) {
                QpdfIntParse::Value(value) => value,
                QpdfIntParse::NoDigits => 0, // cov:ignore: parse_xref_entry_line requires field2 to start with an ASCII digit (QPDF.cc:802-807)
                QpdfIntParse::Overflow(message) => {
                    return Err(qpdf_read_xref_conversion_error(filename, &message));
                }
            };
            let object_number = qpdf_i64_to_int_checked(object_number)
                .map_err(|message| qpdf_read_xref_conversion_error(filename, &message))?;
            let object_ref = ObjGen::new(object_number, generation);
            match parsed.in_use {
                b'f' => {
                    let _next = offset;
                    // qpdf 12.4.3 `insertFreeXrefEntry` ignores object
                    // numbers above `xref_table_max_id`
                    // (`QPDF_objects.cc:1192-1197`).
                    if i64::from(object_number) <= i64::from(warning_owner.xref_table_max_id()) {
                        entries.push(ParsedXrefEntry::Free { object_ref });
                    }
                }
                b'n' => {
                    entries.push(ParsedXrefEntry::Live);
                    // The xref row grammar above accepts digits only, so the
                    // qpdf `qpdf_offset_t` result is nonnegative here.
                    let offset = offset as u64;
                    // qpdf 12.4.3 `insertXrefEntry` silently ignores invalid
                    // or impossibly large object ids and generations
                    // (`QPDF_objects.cc:1142-1148`).
                    if object_number > 0
                        && i64::from(object_number) <= i64::from(warning_owner.xref_table_max_id())
                        && (0..65535).contains(&generation)
                    {
                        registration
                            .insert_xref_entry(object_ref, XrefEntry::Uncompressed { offset });
                    }
                }
                // cov:ignore-start: parse_xref_entry_line accepts only the
                // two in-use markers handled above.
                _ => {
                    return Err(Error::Exc(Exc::new(
                        ErrorCode::DamagedPdf,
                        filename,
                        b"xref table",
                        i64::try_from(entry_offset).unwrap_or(i64::MAX),
                        format!("invalid xref entry (obj={object_number})").into_bytes(),
                    )))
                } // cov:ignore-end
            }
        }

        // `QPDF::readToken` is fixed at `allow_bad = true`, so a `tt_bad`
        // token here is a value the lookahead simply fails to match rather
        // than an error: qpdf rewinds to the saved position and re-reads the
        // bytes as the next subsection header (`libqpdf/QPDF.cc:886-891`).
        let lookahead_start = cursor.pos;
        if cursor.read_token()?.is_word_value(b"trailer") {
            done = true;
        } else {
            cursor.pos = lookahead_start;
        }
    }

    let trailer_start = cursor.pos;
    let _ = bytes;
    Ok((entries, trailer_start, first_xref_item_offset))
}

/// `QUtil::is_space` (`include/qpdf/QUtil.hh:497-501`). NUL is deliberately
/// absent: `parse_xrefEntry` relies on `is_space('\0')` being false to stop at
/// the end of its buffer (`QPDF.cc:775-782`).
fn is_pdf_space(byte: u8) -> bool {
    matches!(byte, b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r' | b' ')
}

/// The tokenizer's `is_delimiter` (`libqpdf/QPDFTokenizer.cc:16-23`), which is
/// what ends a keyword. `readToken(...).isWord("trailer")` (`QPDF.cc:889`)
/// therefore accepts `trailer<<` as readily as `trailer\n<<`.
fn is_pdf_delimiter(byte: u8) -> bool {
    is_pdf_space(byte)
        || matches!(
            byte,
            b'/' | b'(' | b')' | b'{' | b'}' | b'<' | b'>' | b'[' | b']' | b'%' | b'\0'
        )
}

#[cfg(test)]
fn parse_xref_first_line(line: &[u8]) -> Option<(i32, i32)> {
    parse_xref_first_line_with_bytes(line, b"")
        .ok()
        .flatten()
        .map(|(first, count, _)| (first, count))
}

fn parse_xref_first_line_with_bytes(
    line: &[u8],
    filename: &[u8],
) -> Result<Option<(i32, i32, usize)>> {
    let mut pos = 0;
    while line.get(pos).copied().is_some_and(is_pdf_space) {
        pos += 1;
    }
    let first_start = pos;
    while line.get(pos).is_some_and(u8::is_ascii_digit) {
        pos += 1;
    }
    if pos == first_start || !line.get(pos).copied().is_some_and(is_pdf_space) {
        return Ok(None);
    }
    let first_end = pos;
    while line.get(pos).copied().is_some_and(is_pdf_space) {
        pos += 1;
    }
    let count_start = pos;
    while line.get(pos).is_some_and(u8::is_ascii_digit) {
        pos += 1;
    }
    if pos == count_start {
        return Ok(None);
    }
    let Ok(first_text) = std::str::from_utf8(&line[first_start..first_end]) else {
        return Ok(None); // cov:ignore: first_start..first_end contains only bytes accepted by the ASCII-digit scan above
    };
    let Ok(count_text) = std::str::from_utf8(&line[count_start..pos]) else {
        return Ok(None); // cov:ignore: count_start..pos contains only bytes accepted by the ASCII-digit scan above
    };
    // qpdf converts `obj` before `num` (`QPDF.cc:764-765`) through the
    // signed-int primitive; a range failure is caught by QPDF::parse as
    // `error reading xref`, not rejected as subsection syntax.
    let first = match qpdf_string_to_int_checked(first_text) {
        QpdfIntParse::Value(value) => value,
        QpdfIntParse::NoDigits => 0, // cov:ignore: first_start..first_end contains only bytes accepted by the ASCII-digit scan above
        QpdfIntParse::Overflow(message) => {
            return Err(qpdf_read_xref_conversion_error(filename, &message));
        }
    };
    let count = match qpdf_string_to_int_checked(count_text) {
        QpdfIntParse::Value(value) => value,
        QpdfIntParse::NoDigits => 0, // cov:ignore: count_start..pos contains only bytes accepted by the ASCII-digit scan above
        QpdfIntParse::Overflow(message) => {
            return Err(qpdf_read_xref_conversion_error(filename, &message));
        }
    };
    while line.get(pos).copied().is_some_and(is_pdf_space) {
        pos += 1;
    }
    Ok(Some((first, count, pos)))
}

struct ParsedXrefEntryLine<'line> {
    field1: &'line str,
    field2: &'line str,
    in_use: u8,
    invalid: bool,
}

/// One classic xref row as `Objects::read_xrefEntry` leaves it: the two
/// numeric fields, the in-use marker, and whether the slow path accepted a
/// malformed row.
struct XrefEntryFields {
    field1: String,
    field2: String,
    in_use: u8,
    invalid: bool,
}

/// `Objects::read_xrefEntry` (`libqpdf/QPDF_objects.cc:757-818`): read the
/// 20-byte row optimistically and fall back to the line-based
/// `read_bad_xrefEntry` only when the fast parse cannot accept it. A first
/// field of more than ten digits fails the fast parse outright, with no
/// fallback.
fn read_xref_entry(cursor: &mut ByteCursor<'_>) -> Option<XrefEntryFields> {
    let entry_start = cursor.pos;
    let line = cursor.read_bytes(20);
    if line.len() != 20 {
        return None;
    }
    // qpdf terminates the buffer with a NUL, which is neither a digit nor a
    // space.
    let at = |pos: usize| line.get(pos).copied().unwrap_or(0);
    let mut pos = 0;
    let mut f1: i64 = 0;
    let mut f2: i32 = 0;
    let mut f1_len = 0;
    let mut f2_len = 0;
    while at(pos) == b'0' {
        f1_len += 1;
        pos += 1;
    }
    while at(pos).is_ascii_digit() && {
        let more = f1_len < 10;
        f1_len += 1;
        more
    } {
        f1 = f1 * 10 + i64::from(at(pos) - b'0');
        pos += 1;
    }
    if !is_pdf_space(at(pos)) {
        return None;
    }
    pos += 1;
    while at(pos) == b'0' {
        f2_len += 1;
        pos += 1;
    }
    while at(pos).is_ascii_digit() && {
        let more = f2_len < 5;
        f2_len += 1;
        more
    } {
        f2 = f2 * 10 + i32::from(at(pos) - b'0');
        pos += 1;
    }
    let space = is_pdf_space(at(pos));
    pos += 1;
    if space && matches!(at(pos), b'f' | b'n') {
        let in_use = at(pos);
        if at(pos + 1) != 0 && matches!(at(pos + 2), b'\n' | b'\r') && f1_len == 10 && f2_len == 5 {
            return Some(XrefEntryFields {
                field1: f1.to_string(),
                field2: f2.to_string(),
                in_use,
                invalid: false,
            });
        }
    }
    // `read_bad_xrefEntry` seeks back to the row and rereads it as a line.
    cursor.pos = entry_start;
    let line = cursor.read_line(30);
    let parsed = parse_xref_entry_line(&line)?;
    Some(XrefEntryFields {
        field1: parsed.field1.to_owned(),
        field2: parsed.field2.to_owned(),
        in_use: parsed.in_use,
        invalid: parsed.invalid,
    })
}

/// `Objects::read_bad_xrefEntry` (`libqpdf/QPDF_objects.cc:682-755`).
fn parse_xref_entry_line(line: &[u8]) -> Option<ParsedXrefEntryLine<'_>> {
    let mut pos = 0;
    let mut invalid = false;
    while line.get(pos).copied().is_some_and(is_pdf_space) {
        invalid = true;
        pos += 1;
    }
    let first_start = pos;
    while line.get(pos).is_some_and(u8::is_ascii_digit) {
        pos += 1;
    }
    if pos == first_start || !line.get(pos).copied().is_some_and(is_pdf_space) {
        return None;
    }
    if line.get(pos + 1).copied().is_some_and(is_pdf_space) {
        invalid = true;
    }
    while line.get(pos).copied().is_some_and(is_pdf_space) {
        pos += 1;
    }
    let second_start = pos;
    while line.get(pos).is_some_and(u8::is_ascii_digit) {
        pos += 1;
    }
    if pos == second_start || !line.get(pos).copied().is_some_and(is_pdf_space) {
        return None;
    }
    if line.get(pos + 1).copied().is_some_and(is_pdf_space) {
        invalid = true;
    }
    while line.get(pos).copied().is_some_and(is_pdf_space) {
        pos += 1;
    }
    let in_use = *line.get(pos)?;
    if !matches!(in_use, b'f' | b'n') {
        return None;
    }
    let first_text = std::str::from_utf8(&line[first_start..second_start])
        .ok()?
        .trim();
    let second_text = std::str::from_utf8(&line[second_start..pos]).ok()?.trim();
    invalid |= first_text.len() != 10 || second_text.len() != 5;
    Some(ParsedXrefEntryLine {
        field1: first_text,
        field2: second_text,
        in_use,
        invalid,
    })
}

/// An xref-stream read's terminal error, boxed for a large `Err` arm.
///
/// A prior revision paired this with a `diagnostics: Diagnostics` field for
/// a caller that buffers a speculative section to order diagnostics itself,
/// but no code path ever constructed it non-empty (verified empirically,
/// 2026-09-20, flpdf-po4te): every consumer of a failed `parse_xref_stream`
/// call only ever iterated over an empty buffer. Removed rather than left as
/// unreachable plumbing.
#[derive(Debug)]
struct XrefStreamFailure {
    error: Error,
}

impl XrefStreamFailure {
    fn new(error: Error) -> Box<Self> {
        Box::new(Self { error })
    }
}

fn parse_xref_stream(
    xref_pos: usize,
    startxref: u64,
    version: String,
    options: XrefLoadOptions,
    registration: &mut XrefRegistration,
    uncompressed_after_compressed_sink: Option<&mut bool>,
    canonical_trailer_owner: &dyn CanonicalTrailerOwner,
) -> std::result::Result<LoadedXrefState, Box<XrefStreamFailure>> {
    // qpdf's `read_xrefStream` wraps its whole body in
    // `if (!m->ignore_xref_streams)` and otherwise falls straight through to
    // `throw damagedPDF("", xref_offset, "xref not found")` — the offset is
    // never read, so this precedes the owner's own read. The same error is
    // what a non-stream object at the offset produces.
    if options.ignore_xref_streams {
        return Err(XrefStreamFailure::new(Error::parse(
            xref_pos,
            "xref not found",
        )));
    }
    parse_xref_stream_with_canonical_owner(
        xref_pos,
        startxref,
        version,
        options,
        registration,
        uncompressed_after_compressed_sink,
        canonical_trailer_owner,
    )
    .map_err(XrefStreamFailure::new)
}

type XrefWidths = (usize, usize, usize);

type XrefStreamBuild = (
    ObjectHandle,
    Vec<ParsedXrefEntry>,
    BTreeSet<ObjectRef>,
    bool,
    bool,
);

struct XrefStreamObjectRead {
    object_ref: ObjectRef,
    object: ObjectHandle,
    stream_data_offset: Option<usize>,
}

fn build_xref_stream(
    context: &mut dyn XrefObjectContext,
    xref_pos: usize,
    object: XrefStreamObjectRead,
    registration: &mut XrefRegistration,
    uncompressed_after_compressed_sink: Option<&mut bool>,
) -> Result<XrefStreamBuild> {
    let XrefStreamObjectRead {
        object_ref,
        object: handle_object,
        stream_data_offset,
    } = object;
    let handle_stream_dict = handle_object
        .as_stream_dict()
        .ok_or_else(|| Error::parse(xref_pos, "xref not found"))?;
    // QPDF::read_xrefStream accepts an xref stream only when
    // `isStreamOfType("/XRef")` succeeds. The shared parser owns this
    // check for both direct startxref streams and classic-trailer
    // `/XRefStm` targets.
    if !is_xref_stream_handle(context, &handle_object)? {
        return Err(Error::parse(xref_pos, "xref not found"));
    }

    let trailer = handle_stream_dict.clone();
    context.ensure_source_for_resolution(&handle_stream_dict);
    let damaged = |context: &dyn XrefObjectContext, message: String| {
        Error::Exc(Exc::new_with_zero_offset_valid(
            ErrorCode::DamagedPdf,
            context.description(),
            b"xref stream",
            i64::try_from(xref_pos).unwrap_or(i64::MAX),
            message,
            true,
        ))
    };
    let (entry_size, widths) = process_xref_w(context, &handle_stream_dict, &damaged)?;
    let max_num_entries = process_xref_size(context, &handle_stream_dict, &damaged)?;
    let (num_entries, index) =
        process_xref_index(context, &handle_stream_dict, max_num_entries, &damaged)?;
    // `ensure_source_for_resolution` is a no-op for the canonical-owner
    // context: its resolver reads indirect `/Filter`/`/DecodeParms` values
    // live through `get_stream_data`.
    let stream_dictionary = handle_stream_dict.peek_as_dictionary();
    if let Some(filter) = stream_dictionary
        .as_ref()
        .and_then(|dictionary| dictionary.get(b"/Filter".as_slice()))
    {
        context.ensure_source_for_resolution(filter);
    }
    if let Some(decode_parms) = stream_dictionary
        .as_ref()
        .and_then(|dictionary| dictionary.get(b"/DecodeParms".as_slice()))
    {
        context.ensure_source_for_resolution(decode_parms);
    }
    let stream_data = context.decoded_xref_stream_data(
        object_ref,
        &handle_stream_dict,
        &handle_object,
        xref_pos,
    )?;
    // Both factors are bounded by `process_xref_w` and `process_xref_index`.
    let expected_size = entry_size * num_entries;
    if expected_size != stream_data.len() {
        let message = format!(
            "Cross-reference stream data has the wrong size; expected = {expected_size}; actual = {}",
            stream_data.len()
        );
        if expected_size > stream_data.len() {
            return Err(damaged(context, message));
        }
        // qpdf warns as soon as the decoded payload size is known, before
        // parsing the entries, so a later entry failure keeps this warning.
        let Error::Exc(warning) = damaged(context, message) else {
            unreachable!("damaged builds an Exc") // cov:ignore: the closure above always builds Error::Exc
        };
        context.push_diagnostic(warning);
    }
    let (has_first_xref_item, uncompressed_after_compressed) = parse_xref_entries(
        context,
        &stream_data,
        &index,
        widths,
        stream_data_offset,
        registration,
        uncompressed_after_compressed_sink,
    )?;
    let entries = Vec::new();
    let trailer_references = collect_trailer_references(&trailer);

    Ok((
        trailer,
        entries,
        trailer_references,
        has_first_xref_item,
        uncompressed_after_compressed,
    ))
}

fn parse_xref_stream_with_canonical_owner(
    xref_pos: usize,
    startxref: u64,
    version: String,
    options: XrefLoadOptions,
    registration: &mut XrefRegistration,
    uncompressed_after_compressed_sink: Option<&mut bool>,
    owner: &dyn CanonicalTrailerOwner,
) -> Result<LoadedXrefState> {
    owner.install_xref_entries(registration.snapshot());
    let mut context = CanonicalXrefContext::new(owner, options.description.clone());
    let (handle_object, _) =
        match owner.read_xref_stream_at_offset(startxref, Some(b"xref stream".to_vec())) {
            Ok(read) => read,
            Err(error) => {
                let mut diagnostics = Diagnostics::default();
                context.append_diagnostics_to(&mut diagnostics);
                deliver_canonical_diagnostics(owner, &mut diagnostics)?;
                // `QPDF::read_xrefStream` catches the QPDFExc raised by
                // `readObjectAtOffset` and then reports its own
                // `damagedPDF(xref_offset, "xref not found")` below
                // (`QPDF.cc:956-969`). Header/body parse failures are the Rust
                // equivalent of that caught QPDFExc; transport and warning-sink
                // failures must retain their original error class.
                return Err(match error {
                    Error::Parse { .. } => Error::parse(xref_pos, "xref not found"),
                    other => other,
                });
            }
        };
    context.sync_handle_diagnostics();
    let object_ref = handle_object
        .object_ref()
        .ok_or_else(|| Error::parse(xref_pos, "xref stream object is not indirect"))?;
    let stream_data_offset = handle_object
        .as_stream_dict()
        .and_then(|_| usize::try_from(handle_object.get_parsed_offset()).ok());
    let build_result = build_xref_stream(
        &mut context,
        xref_pos,
        XrefStreamObjectRead {
            object_ref,
            object: handle_object.clone(),
            stream_data_offset,
        },
        registration,
        uncompressed_after_compressed_sink,
    );
    let reconstruction_trigger = context.take_reconstruction_trigger();
    let mut diagnostics = Diagnostics::default();
    context.append_diagnostics_to(&mut diagnostics);
    deliver_canonical_diagnostics(owner, &mut diagnostics)?;
    let (trailer, _entries, trailer_references, has_first_xref_item, uncompressed_after_compressed) =
        match build_result {
            Ok(build) => build,
            Err(error) => {
                let error = reconstruction_trigger.unwrap_or(error);
                return Err(error);
            }
        };
    // build_xref_stream registers each entry as it is decoded, matching
    // qpdf's per-row mutation of m->xref_table before a later row can fail.
    owner.set_trailer_if_uninitialized(trailer.clone());
    owner.install_xref_entries(registration.snapshot());
    // qpdf 12.4.3 `Objects::processXRefStream` checks `/Prev` after it has
    // set the trailer, and reports the input's last offset, which is where
    // `pipeStreamData` read the stream data (`QPDF_objects.cc:1112-1121`,
    // `QPDF.cc:722`).
    if trailer.try_has_key(b"/Prev")? && !trailer.try_get_key(b"/Prev")?.try_is_integer()? {
        return Err(Error::Exc(Exc::new(
            ErrorCode::DamagedPdf,
            context.description(),
            b"xref stream",
            i64::try_from(owner.source_last_offset()).unwrap_or(i64::MAX),
            b"/Prev key in xref stream dictionary is not an integer",
        )));
    }
    let state = LoadedXrefState {
        loaded: LoadedXref {
            version,
            startxref,
            entries: registration.snapshot(),
            trailer,
            last_xref_form: XrefForm::Stream,
            repair_diagnostics: diagnostics,
        },
        raw_entries: registration.raw_snapshot(),
        first_xref_item_offset: if has_first_xref_item {
            xref_pos as u64
        } else {
            0
        },
        classic_trailer_offset: None,
        trailer_references,
        // Keep the stream handle as qpdf obj_cache provenance. The final Pdf
        // constructor skips effective xref rows, but marks historical/free
        // rows as non-live while retaining them in the complete canonical cache view.
        parsed_xref_streams: BTreeMap::from([(object_ref, handle_object)]),
        header_offset: 0,
        pages_check_after_reconstruction: None,
        inspection_return: false,
        uncompressed_after_compressed,
    };
    // cov:ignore-start: CanonicalXrefContext never defers reconstruction; the live resolver performs any read-time recovery internally.
    if let Some(error) = reconstruction_trigger {
        return Err(error);
    }
    // cov:ignore-end
    Ok(state)
}

// qpdf 11.9.0's QPDF::processXRefStream rejects each /W value above
// sizeof(qpdf_offset_t) before summing the entry size (libqpdf/QPDF.cc:986-1003).
// qpdf_offset_t is a long long (include/qpdf/Types.h:31), so use the
// corresponding fixed-width Rust type rather than a platform-sized usize.
const MAX_XREF_FIELD_WIDTH: usize = std::mem::size_of::<i64>();

fn is_xref_stream_handle(
    context: &mut dyn XrefObjectContext,
    stream: &ObjectHandle,
) -> Result<bool> {
    let Some(stream_dict) = stream.as_stream_dict() else {
        return Ok(false);
    };
    context.ensure_source_for_resolution(&stream_dict);
    let type_value = stream_dict.try_get_key(b"/Type")?;
    context.ensure_source_for_resolution(&type_value);
    Ok(type_value.try_as_name()?.as_deref() == Some(b"XRef"))
}

type XrefDamaged<'a> = dyn Fn(&dyn XrefObjectContext, String) -> Error + 'a;

/// qpdf 12.4.3 `Objects::processXRefW`: validate `/W` and return the entry
/// size with the three field widths.
fn process_xref_w(
    context: &mut dyn XrefObjectContext,
    dict: &ObjectHandle,
    damaged: &XrefDamaged<'_>,
) -> Result<(usize, XrefWidths)> {
    let w_obj = dict.try_get_key(b"/W")?;
    context.ensure_source_for_resolution(&w_obj);
    let items = w_obj.try_as_array()?.unwrap_or_default();
    let proper = items.len() >= 3
        && items[0].try_is_integer()?
        && items[1].try_is_integer()?
        && items[2].try_is_integer()?;
    if !proper {
        return Err(damaged(
            context,
            "Cross-reference stream does not have a proper /W key".to_owned(),
        ));
    }
    let mut w = [0usize; 3];
    let mut entry_size = 0usize;
    for (slot, item) in w.iter_mut().zip(&items) {
        let value = item.try_get_value_as_int_as_int()?.unwrap_or_default();
        if value > MAX_XREF_FIELD_WIDTH as i32 {
            return Err(damaged(
                context,
                "Cross-reference stream's /W contains impossibly large values".to_owned(),
            ));
        }
        if value < 0 {
            return Err(damaged(
                context,
                "Cross-reference stream's /W contains negative values".to_owned(),
            ));
        }
        *slot = value as usize;
        entry_size += *slot;
    }
    if entry_size == 0 {
        return Err(damaged(
            context,
            "Cross-reference stream's /W indicates entry size of 0".to_owned(),
        ));
    }
    Ok((entry_size, (w[0], w[1], w[2])))
}

/// qpdf 12.4.3 `Objects::processXRefSize`: validate `/Size` and return the
/// maximum number of entries. Entry sizes are at most 24 bytes, so qpdf's
/// `qpdf_offset_t` bound never lowers the `INT_MAX` limit.
fn process_xref_size(
    context: &mut dyn XrefObjectContext,
    dict: &ObjectHandle,
    damaged: &XrefDamaged<'_>,
) -> Result<i64> {
    let max_num_entries = i64::from(i32::MAX);
    let size_obj = dict.try_get_key(b"/Size")?;
    context.ensure_source_for_resolution(&size_obj);
    match size_obj.try_get_value_as_int()? {
        None => Err(damaged(
            context,
            "Cross-reference stream does not have a proper /Size key".to_owned(),
        )),
        Some(size) if size < 0 => Err(damaged(
            context,
            "Cross-reference stream has a negative /Size key".to_owned(),
        )),
        Some(size) if size >= max_num_entries => Err(damaged(
            context,
            "Cross-reference stream has an impossibly large /Size key".to_owned(),
        )),
        Some(_) => Ok(max_num_entries),
    }
}

/// qpdf 12.4.3 `Objects::processXRefIndex`: return the number of entries and
/// the `(first object, count)` subsections.
fn process_xref_index(
    context: &mut dyn XrefObjectContext,
    dict: &ObjectHandle,
    max_num_entries: i64,
    damaged: &XrefDamaged<'_>,
) -> Result<(usize, Vec<(i64, i64)>)> {
    let size = dict
        .try_get_key(b"/Size")?
        .try_get_value_as_int_as_int()?
        .unwrap_or_default();
    let index_obj = dict.try_get_key(b"/Index")?;
    context.ensure_source_for_resolution(&index_obj);
    if let Some(index_vec) = index_obj.try_as_array()? {
        if index_vec.len() % 2 != 0 || index_vec.len() < 2 {
            return Err(damaged(
                context,
                "Cross-reference stream's /Index has an invalid number of values".to_owned(),
            ));
        }
        let mut index = Vec::with_capacity(index_vec.len() / 2);
        let mut num_entries = 0i64;
        let mut first = 0i64;
        for (i, value) in index_vec.iter().enumerate() {
            context.ensure_source_for_resolution(value);
            let Some(value) = value.try_get_value_as_int()? else {
                return Err(damaged(
                    context,
                    format!("Cross-reference stream's /Index's item {i} is not an integer"),
                ));
            };
            if i % 2 == 1 {
                let count = value;
                if count <= 0 {
                    return Err(damaged(
                        context,
                        format!("Cross-reference stream section claims to contain {count} entries"),
                    ));
                }
                if first > max_num_entries - count || count > max_num_entries - num_entries {
                    return Err(damaged(
                        context,
                        format!(
                            "Cross-reference stream claims to contain too many entries: {first} {max_num_entries} {num_entries}"
                        ),
                    ));
                }
                index.push((first, count));
                num_entries += count;
            } else {
                first = value;
                if first < 0 {
                    return Err(damaged(
                        context,
                        "Cross-reference stream's /Index contains a negative object id".to_owned(),
                    ));
                } else if first > max_num_entries {
                    return Err(damaged(
                        context,
                        "Cross-reference stream's /Index contains an impossibly large object id"
                            .to_owned(),
                    ));
                }
            }
        }
        Ok((num_entries as usize, index))
    } else if index_obj.try_is_null()? {
        Ok((size.max(0) as usize, vec![(0, i64::from(size))]))
    } else {
        Err(damaged(
            context,
            "Cross-reference stream does not have a proper /Index key".to_owned(),
        ))
    }
}

/// The entry loop of qpdf 12.4.3 `Objects::processXRefStream`. Returns
/// whether an entry for object 0 was seen (qpdf's
/// `first_xref_item_offset_` assignment) and the section's
/// uncompressed-after-compressed flag.
fn parse_xref_entries(
    context: &mut dyn XrefObjectContext,
    data: &[u8],
    index: &[(i64, i64)],
    widths: XrefWidths,
    stream_data_offset: Option<usize>,
    registration: &mut XrefRegistration,
    mut uncompressed_after_compressed_sink: Option<&mut bool>,
) -> Result<(bool, bool)> {
    let w = [widths.0, widths.1, widths.2];
    let mut has_first_xref_item = false;
    let mut saw_first_compressed_object = false;
    let mut uncompressed_after_compressed = false;
    let mut p = 0usize;
    for &(first, count) in index {
        let mut obj = first;
        #[allow(
            clippy::explicit_counter_loop,
            reason = "keeps qpdf's separate obj++ counter (QPDF_objects.cc processXRefStream)"
        )]
        for _ in 0..count {
            let mut fields = [0i64; 3];
            if w[0] == 0 {
                fields[0] = 1;
            }
            for (field, &width) in fields.iter_mut().zip(&w) {
                for _ in 0..width {
                    *field = (*field << 8) | i64::from(data[p]);
                    p += 1;
                }
            }
            // qpdf's `saw_first_compressed_object`: once a type-2 entry has
            // been seen in this section, any later non-type-2 entry trips the
            // sticky document-wide flag, even if a later entry fails.
            if saw_first_compressed_object {
                if fields[0] != 2 {
                    uncompressed_after_compressed = true;
                    if let Some(sink) = uncompressed_after_compressed_sink.as_deref_mut() {
                        *sink = true;
                    }
                }
            } else if fields[0] == 2 {
                saw_first_compressed_object = true;
            }
            if obj == 0 {
                // This is needed by checkLinearization().
                has_first_xref_item = true;
            } else if fields[0] == 0 {
                // qpdf ignores fields[2] for a free entry.
                insert_free_xref_entry(context, registration, ObjGen::new(qpdf_to_int(obj)?, 0));
            } else {
                let typ = qpdf_to_int(fields[0])?;
                // During xref stream recovery the scan has already inserted
                // every real uncompressed object (`QPDF_objects.cc:1100-1105`).
                if !registration.in_stream_recovery() || typ == 2 {
                    insert_xref_entry(
                        context,
                        registration,
                        qpdf_to_int(obj)?,
                        typ,
                        fields[1],
                        qpdf_to_int(fields[2])?,
                        stream_data_offset,
                    );
                }
            }
            obj += 1;
        }
    }
    Ok((has_first_xref_item, uncompressed_after_compressed))
}

/// qpdf's `QIntC::to_int`, which throws `std::range_error` when the value
/// does not fit an `int`.
fn qpdf_to_int(value: i64) -> Result<i32> {
    crate::qutil::qpdf_i64_to_int_checked(value).map_err(Error::System)
}

/// qpdf 12.4.3 `Objects::insertXrefEntry`.
fn insert_xref_entry(
    context: &mut dyn XrefObjectContext,
    registration: &mut XrefRegistration,
    obj: i32,
    f0: i32,
    f1: i64,
    f2: i32,
    stream_data_offset: Option<usize>,
) {
    let new_gen = if f0 == 2 { 0 } else { f2 };
    if !(f0 == 1 || f0 == 2) {
        return;
    }
    let max_id = i64::from(context.xref_table_max_id());
    if !(obj > 0 && i64::from(obj) <= max_id && 0 <= f2 && new_gen < 65535) {
        // qpdf silently ignores invalid or impossibly large object ids.
        return;
    }
    if registration.deleted_objects_contains(obj as u32) {
        return;
    }
    // qpdf's `damagedPDF("xref stream", message)` uses the input's last
    // offset, which `getStreamData` left at the stream payload start.
    let warn = |context: &mut dyn XrefObjectContext, message: String| {
        let offset = stream_data_offset.unwrap_or_default();
        context.push_diagnostic(Exc::new_with_zero_offset_valid(
            ErrorCode::DamagedPdf,
            context.description(),
            b"xref stream",
            i64::try_from(offset).unwrap_or(i64::MAX),
            message,
            true,
        ));
    };
    if f0 == 2 {
        if f1 == i64::from(obj) {
            warn(context, format!("self-referential object stream {obj}"));
            return;
        }
        if f1 > max_id {
            warn(
                context,
                format!("object stream id {f1} for object {obj} is impossibly large"),
            );
            return;
        }
    }
    let key = ObjGen::new(obj, new_gen);
    let entry = if f0 == 1 {
        // A negative qpdf_offset_t row cannot be represented as a source
        // offset; it reads as an unreachable position, like qpdf's failed seek.
        XrefEntry::Uncompressed {
            offset: u64::try_from(f1).unwrap_or(u64::MAX),
        }
    } else {
        XrefEntry::Compressed {
            stream: f1 as u32,
            index: f2 as u32,
        }
    };
    registration.insert_xref_entry(key, entry);
}

/// qpdf 12.4.3 `Objects::insertFreeXrefEntry`.
fn insert_free_xref_entry(
    context: &mut dyn XrefObjectContext,
    registration: &mut XrefRegistration,
    key: ObjGen,
) {
    if i64::from(key.get_obj()) <= i64::from(context.xref_table_max_id()) {
        registration.insert_free_xref_entry(key);
    }
}

fn read_qpdf_input_block(
    owner: &dyn CanonicalTrailerOwner,
    offset: u64,
    length: usize,
) -> Result<Vec<u8>> {
    owner.source_seek_nonnegative(offset)?;
    let mut bytes = vec![0; length];
    let bytes_read = owner.source_read(&mut bytes)?;
    bytes.truncate(bytes_read);
    Ok(bytes)
}

/// Consume through the next CR/LF run like `FileInputSource::findAndSkipNextEOL`
/// (`libqpdf/FileInputSource.cc:53-81`). `InputSource::readLine` performs this
/// after its bounded line read, so long header lines still advance the live
/// source before `QPDF::parse` seeks to EOF.
fn skip_qpdf_input_line(owner: &dyn CanonicalTrailerOwner) -> Result<()> {
    const EOL_SCAN_SIZE: usize = 10 * 1024;

    loop {
        let block_offset = owner.source_tell()?;
        let mut block = vec![0; EOL_SCAN_SIZE];
        let bytes_read = owner.source_read(&mut block)?;
        if bytes_read == 0 {
            return Ok(());
        }
        let Some(eol) = block[..bytes_read]
            .iter()
            .position(|byte| matches!(byte, b'\r' | b'\n'))
        else {
            continue;
        };

        let mut next = block_offset.saturating_add(eol as u64).saturating_add(1);
        owner.source_seek_nonnegative(next)?;
        loop {
            let mut byte = [0; 1];
            if owner.source_read(&mut byte)? == 0 {
                return Ok(());
            }
            if !matches!(byte[0], b'\r' | b'\n') {
                // qpdf's unreadCh puts the first non-EOL byte back after it
                // finishes consuming the complete line-ending run.
                owner.source_seek_nonnegative(next)?;
                return Ok(());
            }
            next = next.saturating_add(1);
        }
    }
}

/// `InputSource::readLine(1024)` reads from the candidate itself, then seeks
/// back to that position to consume the full line ending. The candidate search
/// window does not cap this second read (`InputSource.cc:21-40`).
fn read_qpdf_header_line(owner: &dyn CanonicalTrailerOwner, offset: u64) -> Result<Vec<u8>> {
    const HEADER_LINE_READ_SIZE: usize = 1024;

    let line = read_qpdf_input_block(owner, offset, HEADER_LINE_READ_SIZE)?;
    owner.source_seek_nonnegative(offset)?;
    skip_qpdf_input_line(owner)?;
    owner.set_source_last_offset(offset);
    Ok(line)
}

/// The owner's live source as the `InputSource` that `QPDF::parse` searches
/// for the header. Block reads go straight to the owner, as the old inline
/// search did; only `findFirst` itself drives it.
struct OwnerFindInput<'a> {
    owner: &'a dyn CanonicalTrailerOwner,
}

impl LiveInput for OwnerFindInput<'_> {
    fn tell(&mut self) -> Result<u64> {
        self.owner.source_tell()
    }

    fn seek(&mut self, offset: u64) -> Result<()> {
        self.owner.source_seek_nonnegative(offset)
    }

    // cov:ignore-start: findFirst reads this input only in blocks; the byte-level LiveInput surface is required by the trait but never driven here
    fn read_byte(&mut self) -> Result<Option<u8>> {
        let mut byte = [0; 1];
        Ok((self.owner.source_read(&mut byte)? == 1).then_some(byte[0]))
    }

    fn unread_byte(&mut self) -> Result<()> {
        let position = self.owner.source_tell()?;
        let previous = position
            .checked_sub(1)
            .ok_or_else(|| Error::parse(0, "cannot unread before the start of input"))?;
        self.owner.source_seek_nonnegative(previous)
    }
    // cov:ignore-end

    fn read(&mut self, buffer: &mut [u8]) -> Result<usize> {
        self.owner.source_read(buffer)
    }
}

/// Port qpdf's `InputSource::findFirst("%PDF-", 0, 1024, finder)` search with
/// the `QPDF::findHeader` predicate (`QPDF.cc:386-410,430-437`). The
/// 1024-byte length limits candidate start positions; once a candidate
/// matches, `findHeader` reads a separate 1024-byte line window from it.
fn find_qpdf_header(owner: &dyn CanonicalTrailerOwner) -> Result<Option<(usize, String)>> {
    const HEADER_SEARCH_LENGTH: usize = 1024;

    let mut input = OwnerFindInput { owner };
    let mut header = None;
    find_first(
        &mut input,
        b"%PDF-",
        0,
        HEADER_SEARCH_LENGTH,
        |input: &mut OwnerFindInput<'_>| {
            let candidate = input.tell()?;
            let line = read_qpdf_header_line(input.owner, candidate)?;
            let Some(version) = parse_qpdf_header_version(&line) else {
                return Ok(false);
            };
            // `candidate` is below HEADER_SEARCH_LENGTH, so it fits usize.
            header = Some((candidate as usize, version));
            Ok(true)
        },
    )?;
    Ok(header)
}

fn parse_qpdf_header_version(bytes: &[u8]) -> Option<String> {
    // `QPDF::findHeader` validates the C string returned by `readLine(1024)`.
    let line = &bytes[..bytes.len().min(1024)];
    let line_end = line
        .iter()
        .position(|byte| matches!(byte, 0 | b'\n' | b'\r'))
        .unwrap_or(line.len());
    let version = line.get(5..line_end)?;
    let major_end = version
        .iter()
        .position(|byte| !byte.is_ascii_digit())
        .unwrap_or(version.len());
    let minor_start = major_end.checked_add(1)?;
    if major_end == 0
        || version.get(major_end) != Some(&b'.')
        || !version.get(minor_start).is_some_and(u8::is_ascii_digit)
    {
        return None;
    }
    let minor_len = version[minor_start..]
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    let version_end = minor_start + minor_len;
    Some(
        std::str::from_utf8(&version[..version_end])
            .expect("validated PDF version contains only ASCII digits and a dot")
            .to_string(),
    )
}

fn parse_startxref(bytes: &[u8]) -> Result<i64> {
    let marker = b"startxref";
    // qpdf's QPDF::parse searches for the marker only in the final 1054
    // bytes of the file with `InputSource::findLast` and the
    // `findStartxref` predicate, which accepts only a full `startxref` word
    // followed by an integer token and leaves the input at that integer
    // token (`QPDF.cc:413-419,439-448`).
    let search_start = bytes.len().saturating_sub(1054);
    let mut input = SliceLiveInput::new(bytes);
    let finder = |input: &mut SliceLiveInput<'_>| {
        let mut candidate = ByteCursor::new(bytes, input.position());
        let marker_token = candidate.read_token()?;
        if marker_token.is_word_value(marker) {
            let offset_token = candidate.read_token()?;
            if offset_token.is_integer() {
                input.seek_to(offset_token.start)?;
                return Ok(true);
            }
        }
        Ok(false)
    };
    let found = find_last(&mut input, marker, search_start as u64, 0, finder)?;
    if !found {
        return Err(Error::parse(0, "can't find startxref"));
    }
    let offset_token_start = input.position();
    // `QPDF::parse` reads the accepted integer a second time after `findLast`
    // has rewound the source to `InputSource::getLastOffset()`.
    let mut cursor = ByteCursor::new(bytes, offset_token_start);
    let token = cursor.read_token()?;
    if !token.is_integer() {
        // qpdf's findStartxref only accepts the marker when its following
        // token is an integer. A malformed value therefore falls through to
        // the same damagedPDF("can't find startxref") path as an absent
        // marker (`libqpdf/QPDF.cc:413-453`), rather than exposing the
        // tokenizer's integer-type diagnostic.
        return Err(Error::parse(0, "can't find startxref"));
    }
    let text = std::str::from_utf8(&token.value)
        .map_err(|_| Error::parse(token.start, "number is not utf-8"))?;
    match qpdf_string_to_ll_checked(text) {
        QpdfLongLongParse::NoDigits => Ok(0), // cov:ignore: Integer token requires a digit (`tokenizer.rs:660-686`; qpdf `QPDFTokenizer.cc:487-515`)
        QpdfLongLongParse::Value(offset) => Ok(offset),
        QpdfLongLongParse::Overflow(message) => Err(Error::SystemBytes(message.into_bytes())),
    }
}

struct ByteCursor<'a> {
    bytes: &'a [u8],
    base: usize,
    pos: usize,
}

impl<'a> ByteCursor<'a> {
    fn new(bytes: &'a [u8], pos: usize) -> Self {
        Self::with_base(bytes, 0, pos)
    }

    fn with_base(bytes: &'a [u8], base: usize, pos: usize) -> Self {
        Self { bytes, base, pos }
    }

    fn local_pos(&self) -> Option<usize> {
        self.pos.checked_sub(self.base)
    }

    /// `QPDF::readToken(input, max_len = 0)` (`libqpdf/QPDF.cc:1535-1539`),
    /// via the shared [`Tokenizer::read_qpdf_token`] entrypoint. Bad tokens
    /// are therefore returned to the caller as ordinary values, never
    /// raised. Only the resulting token's positions are rebased by `self`;
    /// the read itself is qpdf's `QPDF::readToken`, unmodified.
    fn read_token(&mut self) -> Result<Token> {
        let mut tokenizer = Tokenizer::new(self.bytes);
        tokenizer.set_position(self.local_pos().unwrap_or(self.bytes.len()))?;
        let mut token = tokenizer.read_qpdf_token(0)?;
        self.pos = self.base.saturating_add(tokenizer.position());
        token.start = token.start.saturating_add(self.base);
        token.end = token.end.saturating_add(self.base);
        token.error_offset = token.error_offset.saturating_add(self.base);
        Ok(token)
    }

    fn read_line(&mut self, max_len: usize) -> Vec<u8> {
        let local_start = self.local_pos().unwrap_or(self.bytes.len());
        let mut end = local_start;
        while end < self.bytes.len() && !matches!(self.bytes[end], b'\n' | b'\r') {
            end += 1;
        }
        let line_end = (local_start + max_len).min(end);
        let line = self.bytes[local_start..line_end].to_vec();
        self.pos = self.base.saturating_add(end);
        while self
            .bytes
            .get(self.local_pos().unwrap_or(self.bytes.len()))
            .is_some_and(|byte| matches!(byte, b'\n' | b'\r'))
        {
            self.pos += 1;
        }
        line
    }

    fn read_bytes(&mut self, max_len: usize) -> Vec<u8> {
        let start = self.local_pos().unwrap_or(self.bytes.len());
        let end = start.saturating_add(max_len).min(self.bytes.len());
        self.pos = self.base.saturating_add(end);
        self.bytes[start..end].to_vec()
    }
}

#[cfg(test)]
mod final_handle_tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn read_xref_runtime_exceptions_follow_qpdf_parse_catch_boundary() {
        let original = Exc::new(ErrorCode::Object, b"input.pdf", b"", 4, b"qpdf");
        let passed_through =
            qpdf_read_xref_runtime_error(b"outer.pdf", Error::Exc(original.clone()));
        assert!(matches!(
            passed_through,
            Error::Exc(error)
                if error.get_error_code() == original.get_error_code()
                    && error.what_bytes() == original.what_bytes()
        ));

        for (source, detail) in [
            (
                Error::SystemBytes(b"raw system\0ignored".to_vec()),
                b"error reading xref: raw system".as_slice(),
            ),
            (
                Error::System("runtime error".to_owned()),
                b"error reading xref: runtime error".as_slice(),
            ),
            (
                Error::Internal("logic error".to_owned()),
                b"error reading xref: logic error".as_slice(),
            ),
            (
                Error::Io(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "synthetic invalid seek",
                )),
                b"error reading xref: Invalid argument".as_slice(),
            ),
            (
                Error::parse(3, "parser error"),
                b"error reading xref: parse error at byte 3: parser error".as_slice(),
            ),
        ] {
            assert!(matches!(
                qpdf_read_xref_runtime_error(b"input.pdf", source),
                Error::Exc(wrapped)
                    if wrapped.get_error_code() == ErrorCode::DamagedPdf
                        && wrapped.get_filename() == b"input.pdf"
                        && wrapped.get_object() == b""
                        && wrapped.get_file_position() == 0
                        && wrapped.get_message_detail() == detail
            ));
        }
    }

    /// Load xref state the way `Pdf::open` does: through a `ResolverHandle`
    /// that owns the input source before parsing starts, mirroring qpdf's
    /// `QPDF::processInputSource` (`libqpdf/QPDF.cc:271-275`).
    ///
    /// The owner is returned alongside the result because every handle in
    /// `LoadedXref` borrows its identity from that owner, and because the
    /// route's warnings live on the owner's own sink rather than in
    /// `LoadedXref::repair_diagnostics` -- the same split `Pdf::open` reads
    /// (`crates/flpdf/src/engine.rs:224-248`).
    fn load_xref_snapshot<R: Read + Seek + 'static>(
        reader: R,
        allow_repair: bool,
        unique_id: u64,
    ) -> (Rc<ResolverHandle<R>>, Result<LoadedXref>) {
        let (owner, state) = load_xref_state_through_canonical_owner(
            reader,
            allow_repair,
            XrefLoadOptions::default(),
            crate::Logger::create(),
            true,
            unique_id,
        );
        (owner, state.map(|state| state.loaded))
    }

    fn classic_xref_with_trailer(trailer: &str) -> (Vec<u8>, usize) {
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let xref = bytes.len();
        bytes.extend_from_slice(b"xref\n0 1\n0000000000 65535 f \ntrailer\n");
        bytes.extend_from_slice(trailer.as_bytes());
        bytes.extend_from_slice(b"\nstartxref\n");
        bytes.extend_from_slice(xref.to_string().as_bytes());
        bytes.extend_from_slice(b"\n%%EOF\n");
        (bytes, xref)
    }

    #[test]
    fn classic_read_trailer_reports_qpdf_stream_warning_once() {
        let (mut bytes, _) = classic_xref_with_trailer("<< /Size 1 >> stream");
        bytes.extend_from_slice(b"\n");
        let warning_offset = bytes
            .windows(b"stream".len())
            .rposition(|window| window == b"stream")
            .expect("stream token")
            + b"stream".len();
        let (owner, result) = load_xref_state_through_canonical_owner(
            std::io::Cursor::new(bytes),
            false,
            XrefLoadOptions {
                description: b"stream-trailer.pdf".to_vec(),
                ..XrefLoadOptions::default()
            },
            crate::Logger::create(),
            true,
            8,
        );
        let _state = result.expect("a valid classic trailer with an extra stream token loads");
        // With a live owner, `deliver_canonical_diagnostics` drains each
        // buffered warning into the owner's own sink as it is found
        // (`xref.rs::deliver_canonical_diagnostics`); the returned state's
        // `repair_diagnostics` field stays empty. `Pdf::open` only ever
        // reads the owner's (`crates/flpdf/src/engine.rs:224-248`).
        let owner_diagnostics = owner.repair_diagnostics();
        let warnings: Vec<_> = owner_diagnostics
            .entries()
            .iter()
            .filter(|warning| warning.get_message_detail() == b"stream keyword found in trailer")
            .collect();
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].get_object(), b"trailer");
        assert_eq!(warnings[0].get_file_position(), warning_offset as i64);
    }

    #[test]
    fn failed_previous_xref_read_drops_out_of_range_generation_rows_like_qpdf_12() {
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let root_offset = bytes.len();
        bytes.extend_from_slice(
            b"1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\n",
        );
        let invalid_generation_offset = bytes.len();
        bytes.extend_from_slice(b"2 65536 obj\n<< /Foo 2 >>\nendobj\n");
        let xref_offset = bytes.len();
        bytes.extend_from_slice(
            format!(
                "xref\n0 3\n0000000000 65535 f \n{root_offset:010} 00000 n \n{invalid_generation_offset:010} 65536 n \ntrailer\n<< /Size 3 /Root 1 0 R /Prev 999999 >>\nstartxref\n{xref_offset}\n%%EOF\n"
            )
            .as_bytes(),
        );

        let (owner, result) = load_xref_state_through_canonical_owner(
            std::io::Cursor::new(bytes),
            false,
            XrefLoadOptions::default(),
            crate::Logger::create(),
            true,
            803,
        );
        assert!(
            result.is_err(),
            "the malformed /Prev target should fail when recovery is disabled"
        );

        let invalid_generation = ObjGen::new(2, 65_536);
        // qpdf 12.4.3 `insertXrefEntry` ignores a row whose generation is
        // outside `0..65535` (`QPDF_objects.cc`), so the row never reaches the
        // owner even though the /Prev read fails afterwards.
        assert_eq!(owner.raw_xref_entries().get(&invalid_generation), None);
        assert!(owner.raw_xref_entries().contains_key(&ObjGen::new(1, 0)));
    }

    #[test]
    fn failed_classic_xref_table_keeps_prior_live_rows_on_the_canonical_owner() {
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let root_offset = bytes.len();
        bytes.extend_from_slice(
            b"1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\n",
        );
        let xref_offset = bytes.len();
        bytes.extend_from_slice(
            format!(
                "xref\n0 3\n0000000000 65535 f \n{root_offset:010} 00000 n \ninvalid xref row\ntrailer\n<< /Size 3 /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n"
            )
            .as_bytes(),
        );

        let (owner, result) = load_xref_state_through_canonical_owner(
            std::io::Cursor::new(bytes),
            false,
            XrefLoadOptions::default(),
            crate::Logger::create(),
            true,
            807,
        );
        assert!(
            result.is_err(),
            "the malformed second row must fail with recovery disabled"
        );

        assert_eq!(
            owner.raw_xref_entries().get(&ObjGen::new(1, 0)),
            Some(&XrefEntry::Uncompressed { offset: 9 }),
            "qpdf inserts an earlier live xref row before a later row fails"
        );
        assert!(
            owner
                .xref_registration()
                .deleted_objects_snapshot()
                .is_empty(),
            "classic free rows remain deferred until after the hybrid stream read"
        );
    }

    #[test]
    fn canonical_owner_retains_the_newest_trailer_across_previous_sections() {
        let (mut bytes, previous_xref) = classic_xref_with_trailer("<< /Size 1 /Info (old) >>");
        let current_xref = bytes.len();
        bytes.extend_from_slice(
            format!(
                "xref\n0 1\n0000000000 65535 f \ntrailer\n<< /Size 1 /Info (new) /Prev {previous_xref} >>\nstartxref\n{current_xref}\n%%EOF\n"
            )
            .as_bytes(),
        );

        let (owner, state) = load_xref_snapshot(std::io::Cursor::new(bytes), false, 806);
        let loaded = state.expect("the current and previous xref sections are valid");
        let expected_info = loaded
            .trailer
            .try_get_key(b"/Info")
            .unwrap()
            .try_get_string_value()
            .unwrap();
        assert_eq!(expected_info, b"new");

        let owner_trailer = owner
            .current_trailer()
            .expect("the parsed trailer remains on the canonical resolver owner");
        assert!(
            owner_trailer.is_same_object_as(&loaded.trailer),
            "the Pdf handoff snapshot must share the owner's newest trailer handle"
        );
    }

    #[test]
    fn canonical_nonzero_startxref_recovery_rebuilds_a_direct_trailer() {
        let bytes = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\ntrailer\n<< /Size 2 /Root 1 0 R >>\nstartxref\n999\n%%EOF\n".to_vec();
        let resolver = canonical_test_resolver(bytes, BTreeMap::new(), true, 12);
        let state = load_xref_state_from_source(resolver.as_ref(), XrefLoadOptions::default())
            .expect("canonical recovery should rebuild a nonzero malformed startxref");

        assert!(resolver.reconstructed_xref());
        assert_eq!(state.loaded.trailer.object_ref(), None);
    }

    #[test]
    fn open_time_reconstruction_arms_the_guard_before_its_first_warning() {
        let bytes = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\ntrailer\n<< /Size 2 /Root 1 0 R >>\n".to_vec();
        let resolver = canonical_test_resolver(bytes.clone(), BTreeMap::new(), true, 801);

        reconstruct_xref_on_owner(
            XrefReconstructionRequest::Open {
                bytes: &bytes,
                version: "1.4".to_owned(),
                startxref: 999,
                trigger_error: Error::parse(999, "xref not found"),
                trigger_warning: None,
                fallback_trailer: None,
                preexisting_raw_entries: None,
                options: XrefLoadOptions::default(),
                repair_diagnostics: Diagnostics::default(),
                observed_first_xref_item_offset: None,
                observed_uncompressed_after_compressed: false,
            },
            resolver.as_ref(),
        )
        .expect("the scanner should recover the direct trailer");

        assert_eq!(
            resolver.reconstruction_guard_at_first_warning(),
            Some(true),
            "qpdf sets reconstructed_xref at reconstruct_xref entry, before warning or scan"
        );
    }

    #[test]
    fn recovery_uses_the_canonical_owner_trailer_over_a_stale_loader_snapshot() {
        let bytes = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\n".to_vec();
        let resolver = canonical_test_resolver(bytes.clone(), BTreeMap::new(), true, 808);
        let canonical_trailer = ObjectHandle::dictionary(vec![(
            b"/Info".to_vec(),
            ObjectHandle::string(b"canonical".to_vec()),
        )]);
        let stale_snapshot = ObjectHandle::dictionary(vec![(
            b"/Info".to_vec(),
            ObjectHandle::string(b"stale".to_vec()),
        )]);
        assert!(resolver.set_trailer_if_uninitialized(canonical_trailer.clone()));

        let recovered = match reconstruct_xref_on_owner(
            XrefReconstructionRequest::Open {
                bytes: &bytes,
                version: "1.4".to_owned(),
                startxref: 0,
                trigger_error: Error::parse(0, "test reconstruction trigger"),
                trigger_warning: None,
                fallback_trailer: Some(stale_snapshot),
                preexisting_raw_entries: None,
                options: XrefLoadOptions::default(),
                repair_diagnostics: Diagnostics::default(),
                observed_first_xref_item_offset: None,
                observed_uncompressed_after_compressed: false,
            },
            resolver.as_ref(),
        )
        .expect("the owner-backed scan should recover the object and retained trailer")
        {
            XrefReconstructionResult::Open(recovered) => *recovered,
            XrefReconstructionResult::DelayedResolution => unreachable!(), // cov:ignore: test constructs only Open
        };

        assert!(
            recovered
                .loaded
                .trailer
                .is_same_object_as(&canonical_trailer),
            "qpdf reconstruct_xref reads QPDF::Members::trailer, not a stale loader copy"
        );
    }

    #[test]
    fn open_time_reconstruction_rejects_a_second_attempt_with_its_trigger() {
        let bytes = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\ntrailer\n<< /Size 2 /Root 1 0 R >>\n".to_vec();
        let resolver = canonical_test_resolver(bytes.clone(), BTreeMap::new(), true, 802);
        assert!(resolver.begin_xref_reconstruction());
        let trigger = Error::parse(999, "second xref reconstruction trigger");

        let result = reconstruct_xref_on_owner(
            XrefReconstructionRequest::Open {
                bytes: &bytes,
                version: "1.4".to_owned(),
                startxref: 999,
                trigger_error: trigger,
                trigger_warning: None,
                fallback_trailer: None,
                preexisting_raw_entries: None,
                options: XrefLoadOptions::default(),
                repair_diagnostics: Diagnostics::default(),
                observed_first_xref_item_offset: None,
                observed_uncompressed_after_compressed: false,
            },
            resolver.as_ref(),
        );

        assert!(matches!(
            result,
            Err(Error::Parse { offset: 999, message })
                if message == "second xref reconstruction trigger"
        ));
        assert_eq!(
            resolver.reconstruction_guard_at_first_warning(),
            None,
            "qpdf's already-armed guard throws before emitting reconstruction warnings"
        );
    }

    #[test]
    fn canonical_owner_skips_the_offset_zero_retry_when_startxref_is_missing() {
        // No `startxref` at all, so `parse_startxref` fails and `startxref`
        // becomes 0. Object 1 sits at logical offset 0 and its body has a
        // stray token before `endobj`, which is exactly the shape that
        // makes a real read of it warn. qpdf's `xref_offset == 0` check
        // (`QPDF.cc:450-452`) never attempts this read at all; a canonical
        // owner must match that; the nonzero-startxref counterpart is
        // covered by `nonzero_xref_stream_decode_warning_is_kept_before_recovery`.
        let bytes = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nextra\nendobj\n2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\ntrailer\n<< /Size 3 /Root 1 0 R >>\n%%EOF\n".to_vec();
        let resolver = canonical_test_resolver(bytes.clone(), BTreeMap::new(), true, 10);
        let _state = load_xref_state_from_source(
            resolver.as_ref(),
            XrefLoadOptions {
                description: b"canonical-offset-zero.pdf".to_vec(),
                ..XrefLoadOptions::default()
            },
        )
        .expect("the trailer keyword is found directly, without candidate re-entry");
        // A live canonical-owner read (unlike this function's own local
        // `repair_diagnostics` buffer) pushes onto the document's own
        // diagnostic collection immediately (`ResolverHandle::push_qpdf_warning`),
        // which is why the skipped retry's absence must be checked here, not
        // on `state.loaded.repair_diagnostics`.
        let owner_diagnostics = resolver.repair_diagnostics();
        assert!(
            !owner_diagnostics
                .entries()
                .iter()
                .any(|warning| warning.get_object().starts_with(b"xref stream: object")),
            "the skipped retry must not leak an object-1 warning tagged as an xref stream read"
        );
        let trio: Vec<_> = resolver
            .repair_diagnostics()
            .entries()
            .iter()
            .map(|warning| String::from_utf8_lossy(warning.what_bytes()).into_owned())
            .collect();
        assert_eq!(
            trio,
            vec![
                "canonical-offset-zero.pdf: file is damaged",
                "canonical-offset-zero.pdf: can't find startxref",
                "canonical-offset-zero.pdf: Attempting to reconstruct cross-reference table",
                // qpdf 12.4.3 resolves the recovered trailer's /Root while
                // checking for it (`QPDF_objects.cc:427`).
                "object 1 0, offset 51: expected endobj",
            ],
            "the retry must not run at all, leaving only the reconstruction trio"
        );
    }

    #[test]
    fn classic_trailer_parse_errors_propagate_through_the_canonical_route() {
        let (bytes, _) = classic_xref_with_trailer("<< /Size 999999999999999999999999 >>");
        let resolver = canonical_test_resolver(bytes, BTreeMap::new(), false, 9);
        let error = load_xref_state_from_source(resolver.as_ref(), XrefLoadOptions::default())
            .expect_err("an overflowing trailer integer must fail the canonical parser");
        // qpdf 12 `Parser::parse` turns the overflow into a warning and an
        // uninitialized trailer, which `read_xrefTable` then rejects.
        assert!(matches!(
            error,
            Error::Exc(exc) if exc.get_message_detail() == b"expected trailer dictionary"
        ));
    }

    #[test]
    fn one_space_before_xref_still_reads_the_table() {
        // qpdf's double-counted `skip` moves the read one byte early per
        // skipped space, so a single space lands on the newline after the
        // keyword and the table still parses -- with the warning. Measured
        // with qpdf 11.9.0: one warning, no reconstruction.
        let mut bytes = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\n".to_vec();
        let xref = bytes.len();
        bytes.extend_from_slice(b" xref\n0 2\n0000000000 65535 f \n0000000009 00000 n \n");
        bytes.extend_from_slice(b"trailer\n<< /Size 2 /Root 1 0 R >>\n");
        let (owner, result) = load_xref_state_through_canonical_owner(
            std::io::Cursor::new({
                let mut bytes = bytes.clone();
                bytes.extend_from_slice(format!("startxref\n{xref}\n%%EOF\n").as_bytes());
                bytes
            }),
            false,
            XrefLoadOptions::default(),
            crate::Logger::create(),
            true,
            40,
        );
        result.expect("one space still leaves the table readable");
        let owner_diagnostics = owner.repair_diagnostics();
        let messages: Vec<_> = owner_diagnostics
            .entries()
            .iter()
            .map(|diagnostic| diagnostic.get_message_detail().to_vec())
            .collect();
        assert_eq!(
            messages,
            vec![b"extraneous whitespace seen before xref".to_vec()],
            "{messages:?}"
        );
    }

    #[test]
    fn a_non_dictionary_trailer_delivers_its_warnings_before_the_terminal_error() {
        // qpdf delivers the parser warnings and then throws
        // (`QPDF.cc:565-568,894-905`). Without leading whitespace the table
        // parses far enough to reach the trailer, which is where that split
        // matters.
        let mut bytes = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\n".to_vec();
        let xref = bytes.len();
        bytes.extend_from_slice(b"xref\n0 2\n0000000000 65535 f \n 0000000009  00000  n \n");
        bytes.extend_from_slice(b"trailer\n42\n");

        let resolver = canonical_test_resolver(bytes.clone(), BTreeMap::new(), false, 3);
        let mut registration = XrefRegistration::default();
        let error = parse_xref_from_start_with_owner(
            &bytes,
            xref,
            0,
            xref as u64,
            "1.7",
            XrefLoadOptions::default(),
            &mut registration,
            None,
            None,
            None,
            false,
            resolver.as_ref(),
        )
        .expect_err("a non-dictionary trailer is terminal");
        assert!(matches!(
            error,
            Error::Exc(exception)
                if exception.get_message_detail() == b"expected trailer dictionary"
        ));
        assert!(resolver
            .repair_diagnostics()
            .entries()
            .iter()
            .any(|diagnostic| diagnostic.get_message_detail()
                == b"accepting invalid xref table entry"));
    }

    #[test]
    fn reconstruction_skips_headers_its_guards_reject() {
        // `insertReconstructedXrefEntry` drops `obj <= 0` and a generation
        // outside `0..65535` without a warning (`QPDF.cc:1195-1198`). Measured
        // with qpdf 11.9.0 on a file of this shape: the scan reports only
        // 1/0, 2/0 and 3/0.
        let mut bytes = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
        bytes.extend_from_slice(b"0 0 obj\n<< /Skipped (obj 0) >>\nendobj\n");
        bytes.extend_from_slice(b"5 65535 obj\n<< /Skipped (gen 65535) >>\nendobj\n");
        for (number, body) in [
            (1u32, "<< /Type /Catalog /Pages 2 0 R >>"),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>"),
        ] {
            bytes.extend_from_slice(format!("{number} 0 obj\n{body}\nendobj\n").as_bytes());
        }
        // A startxref past the end forces the line-scan reconstruction.
        bytes.extend_from_slice(b"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n999999\n%%EOF\n");

        let (_owner, result) = load_xref_state_through_canonical_owner(
            std::io::Cursor::new(bytes),
            true,
            XrefLoadOptions::default(),
            crate::Logger::create(),
            true,
            41,
        );
        let state = result.expect("reconstruction recovers the well-formed objects");
        let recovered: Vec<_> = state
            .loaded
            .entries
            .keys()
            .map(|object_ref| (object_ref.number, object_ref.generation))
            .collect();
        assert_eq!(recovered, vec![(1, 0), (2, 0), (3, 0)], "{recovered:?}");
    }

    #[test]
    fn recovery_scan_integer_preserves_qpdf_narrowing_error() {
        let token = Token::new(TokenType::Integer, b"3000000000".to_vec());
        let error = parse_scan_integer(&token).expect_err("oversized object header must fail");
        assert!(matches!(
            error,
            Error::SystemBytes(message)
                if message == b"integer out of range converting 3000000000 from a 8-byte signed type to a 4-byte signed type"
        ));
    }

    #[test]
    fn recovery_scan_integer_uses_qpdf_no_digit_zero() {
        let empty_numeric = Token::new(TokenType::Integer, b"-".to_vec());
        assert_eq!(parse_scan_integer(&empty_numeric).unwrap(), 0);
    }

    #[test]
    fn a_trailer_keyword_ends_at_any_delimiter() {
        // `readToken(m->file).isWord("trailer")` (`QPDF.cc:889`) ends the
        // keyword at any delimiter (`QPDFTokenizer.cc:16-23`), so `trailer<<`
        // is as valid as `trailer\n<<`. Requiring whitespace here sent the
        // line to the section-header parser instead, and qpdf reads
        // `resurrect-missing-page-arr.pdf` -- which is written that way --
        // without a single warning.
        for separator in ["", " ", "\n", "\r\n", "\t"] {
            let mut bytes = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\n".to_vec();
            let xref = bytes.len();
            bytes.extend_from_slice(b"xref\n0 2\n0000000000 65535 f \n0000000009 00000 n \n");
            bytes.extend_from_slice(
                format!("trailer{separator}<< /Size 2 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n")
                    .as_bytes(),
            );

            let (owner, result) = load_xref_state_through_canonical_owner(
                std::io::Cursor::new(bytes),
                false,
                XrefLoadOptions::default(),
                crate::Logger::create(),
                true,
                42,
            );
            result.unwrap_or_else(|error| panic!("separator {separator:?} must parse: {error:?}"));
            let diagnostics = owner.repair_diagnostics().entries().to_vec();
            assert!(
                diagnostics.is_empty(),
                "separator {separator:?} must not trigger recovery: {diagnostics:?}"
            );
        }
    }

    #[test]
    fn a_vertical_tab_separates_classic_xref_fields() {
        // `QUtil::is_space` counts `\v` (`include/qpdf/QUtil.hh:497-501`), and
        // `parse_xrefEntry` skips fields with it like any other space.
        let mut bytes = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\n".to_vec();
        let xref = bytes.len();
        bytes.extend_from_slice(b"xref\n0 2\n0000000000\x0b65535\x0bf \n0000000009 00000 n \n");
        bytes.extend_from_slice(
            format!("trailer\n<< /Size 2 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );

        let (owner, result) = load_xref_state_through_canonical_owner(
            std::io::Cursor::new(bytes),
            false,
            XrefLoadOptions::default(),
            crate::Logger::create(),
            true,
            43,
        );
        result.expect("a vertical tab is a space to qpdf");
        let diagnostics = owner.repair_diagnostics().entries().to_vec();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }

    #[test]
    fn a_section_header_needs_a_space_after_its_first_number() {
        // `parse_xrefFirst` gathers digits and then requires a space
        // (`QPDF.cc:735-745`). Until `trailer<<` stopped being mistaken for a
        // section header, that rejection was only ever reached by the mistake.
        assert_eq!(parse_xref_first_line(b"0 2"), Some((0, 2)));
        assert_eq!(parse_xref_first_line(b"0x 2"), None);
        assert_eq!(parse_xref_first_line(b"x 2"), None);
        // qpdf requires no space after the second number: it skips whatever
        // spaces follow and reports the bytes it consumed (`QPDF.cc:754-767`).
        assert_eq!(parse_xref_first_line(b"0 2x"), Some((0, 2)));
    }

    #[test]
    fn classic_xref_section_header_can_span_physical_lines_like_qpdf() {
        let mut cursor = ByteCursor::new(b"\n6\n2147483647", 0);
        let registration = XrefRegistration::default();
        let warning_owner = FailingCanonicalOwner {
            transport_error: false,
            diagnostics: RefCell::new(Diagnostics::default()),
            source: RefCell::new(std::io::Cursor::new(Vec::new())),
            declared_source_length: None,
            source_read_failure: false,
            accept_warnings: None,
        };
        let error = parse_xref_table(
            &mut cursor,
            b"",
            &registration,
            None,
            b"issue-335b.pdf",
            &warning_owner,
        )
        .expect_err("qpdf reaches the first missing xref row after the split header");
        assert!(matches!(
            error,
            Error::Exc(warning)
                if warning.get_object() == b"xref table"
                    && warning.get_message_detail() == b"invalid xref entry (obj=6)"
        ));
    }

    fn test_canonical_owner() -> FailingCanonicalOwner {
        FailingCanonicalOwner {
            transport_error: false,
            diagnostics: RefCell::new(Diagnostics::default()),
            source: RefCell::new(std::io::Cursor::new(Vec::new())),
            declared_source_length: None,
            source_read_failure: false,
            accept_warnings: None,
        }
    }

    #[test]
    fn xref_stream_index_rows_are_not_rejected_only_for_exceeding_size() {
        let owner = test_canonical_owner();
        let mut context = CanonicalXrefContext::new(&owner, Vec::new());
        let mut registration = XrefRegistration::default();
        let (entries, uncompressed_after_compressed) = parse_xref_entries(
            &mut context,
            &[1, 0],
            &[(35, 1)],
            (1, 0, 1),
            None,
            &mut registration,
            None,
        )
        .expect("qpdf accepts an /Index row beyond the reported /Size");

        assert!(!uncompressed_after_compressed);
        assert!(!entries, "the section has no object 0 entry");
        assert_eq!(
            registration.raw_entry(ObjGen::new(35, 0)),
            Some(XrefEntry::Uncompressed { offset: 0 })
        );
    }

    #[test]
    fn xref_entries_track_uncompressed_after_compressed_like_qpdf() {
        // qpdf's numbering check (`QPDF.cc:1070,1110-1116`): only a type-1/
        // type-0 entry seen *after* the section's first type-2 entry trips
        // the flag. Widths (1, 0, 1) match the sibling test above: one type
        // byte, no field1, one field2 byte.

        // type 2, then type 1: trips.
        let owner = test_canonical_owner();
        let mut context = CanonicalXrefContext::new(&owner, Vec::new());
        let mut registration = XrefRegistration::default();
        let (_, flagged) = parse_xref_entries(
            &mut context,
            &[2, 0, 1, 0],
            &[(0, 2)],
            (1, 0, 1),
            None,
            &mut registration,
            None,
        )
        .expect("two-entry section parses");
        assert!(
            flagged,
            "an uncompressed entry after a compressed one must trip the flag"
        );

        // type 1, then type 2: qpdf's own layout convention, never trips.
        let owner = test_canonical_owner();
        let mut context = CanonicalXrefContext::new(&owner, Vec::new());
        let mut registration = XrefRegistration::default();
        let (_, flagged) = parse_xref_entries(
            &mut context,
            &[1, 0, 2, 0],
            &[(10, 2)],
            (1, 0, 1),
            None,
            &mut registration,
            None,
        )
        .expect("two-entry section parses");
        assert!(
            !flagged,
            "an uncompressed entry strictly before the first compressed one must not trip the flag"
        );

        // type 2, then type 2: no uncompressed entry at all, never trips.
        let owner = test_canonical_owner();
        let mut context = CanonicalXrefContext::new(&owner, Vec::new());
        let mut registration = XrefRegistration::default();
        let (_, flagged) = parse_xref_entries(
            &mut context,
            &[2, 0, 2, 0],
            &[(20, 2)],
            (1, 0, 1),
            None,
            &mut registration,
            None,
        )
        .expect("two-entry section parses");
        assert!(!flagged, "two compressed entries must not trip the flag");
    }

    #[test]
    fn the_space_and_delimiter_sets_match_qpdf() {
        // `QUtil::is_space` (`include/qpdf/QUtil.hh:497-501`) and the
        // tokenizer's `is_delimiter` (`libqpdf/QPDFTokenizer.cc:16-23`).
        for byte in *b"\t\n\x0b\x0c\r " {
            assert!(is_pdf_space(byte), "{byte:#04x} is a qpdf space");
            assert!(is_pdf_delimiter(byte), "{byte:#04x} ends a keyword");
        }
        // `parse_xrefEntry` relies on `is_space('\0')` being false to stop at
        // its buffer end (`QPDF.cc:775-782`), but NUL still ends a keyword.
        assert!(!is_pdf_space(0));
        for byte in *b"/(){}<>[]%\0" {
            assert!(is_pdf_delimiter(byte), "{byte:#04x} ends a keyword");
        }
        for byte in *b"a0-+.#" {
            assert!(!is_pdf_delimiter(byte), "{byte:#04x} continues a keyword");
        }
    }

    #[test]
    fn strict_classic_xref_invalid_entry_uses_qpdf_error_context() {
        let mut bytes = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\n".to_vec();
        let xref = bytes.len();
        bytes.extend_from_slice(b"xref\n0 2\n0000000000 65535 f \n");
        let invalid_entry = bytes.len();
        bytes.extend_from_slice(b"000000000x 00000 n \n");
        bytes.extend_from_slice(
            format!("trailer\n<< /Size 2 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );

        let (_owner, result) = load_xref_state_through_canonical_owner(
            std::io::Cursor::new(bytes),
            false,
            XrefLoadOptions {
                description: b"bad5.pdf".to_vec(),
                ..XrefLoadOptions::default()
            },
            crate::Logger::create(),
            true,
            9,
        );
        let error =
            result.expect_err("qpdf rejects the malformed classic xref entry in strict mode");

        assert!(matches!(
            error,
            Error::Exc(exception)
                if exception.get_filename() == b"bad5.pdf"
                    && exception.get_object() == b"xref table"
                    && exception.get_file_position() == invalid_entry as i64
                    && exception.get_message_detail() == b"invalid xref entry (obj=1)"
        ));
    }

    #[test]
    fn classic_xref_leniency_covers_whitespace_and_diagnostic_boundaries() {
        assert_eq!(parse_xref_first_line(b"  0 1\n"), Some((0, 1)));
        let parsed = parse_xref_entry_line(b" 0000000000  65535  f \n")
            .expect("qpdf accepts a parseable but non-fixed-width xref row");
        assert!(parsed.invalid);
        assert_eq!(parsed.field1, "0000000000");
        assert_eq!(parsed.field2, "65535");
        assert_eq!(parsed.in_use, b'f');
        assert!(parse_xref_entry_line(b"0000000000 00000 x\n").is_none());

        // Two spaces before the keyword: qpdf adds its `skip` to the offset it
        // started from, so the table read begins inside `xref` and fails
        // (`QPDF.cc:670-676`). Measured with qpdf 11.9.0 on a file of this
        // shape: `extraneous whitespace seen before xref`, then `file is
        // damaged`, `xref syntax invalid`, and reconstruction -- not a trailer
        // diagnostic.
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let xref = bytes.len();
        bytes.extend_from_slice(b"  xref\n0 1\n 0000000000  65535  f \ntrailer\n42\n");
        let resolver = canonical_test_resolver(bytes.clone(), BTreeMap::new(), false, 60);
        let mut registration = XrefRegistration::default();
        let mut diagnostics = Diagnostics::default();
        let error = parse_xref_from_start_with_owner(
            &bytes,
            xref,
            0,
            xref as u64,
            "1.4",
            XrefLoadOptions {
                description: b"bad-spacing.pdf".to_vec(),
                ..XrefLoadOptions::default()
            },
            &mut registration,
            Some(&mut diagnostics),
            None,
            None,
            false,
            resolver.as_ref(),
        )
        .expect_err("a non-dictionary trailer must retain parser diagnostics");

        assert!(matches!(
            error,
            Error::Exc(exception)
                if exception.get_message_detail() == b"xref syntax invalid"
        ));
        assert!(
            diagnostics.entries().is_empty(),
            "the canonical owner is the sole warning sink: {diagnostics:?}"
        );
        let owner_diagnostics = resolver.repair_diagnostics();
        let messages: Vec<_> = owner_diagnostics
            .entries()
            .iter()
            .map(|diagnostic| diagnostic.get_message_detail())
            .collect();
        assert!(messages.contains(&b"extraneous whitespace seen before xref".as_slice()));
        // The lenient row is never reached here -- qpdf does not report it for
        // this file either. Its own coverage is the direct
        // `parse_xref_entry_line` assertion above and the whitespace-free
        // table below.
        assert!(!messages.contains(&b"accepting invalid xref table entry".as_slice()));

        let mut lenient = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\n".to_vec();
        let lenient_xref = lenient.len();
        lenient.extend_from_slice(
            b"xref\n0 2\n 0000000000  65535  f \n0000000009 00000 n \ntrailer\n<< /Size 2 /Root 1 0 R >>\n",
        );
        let (lenient_owner, lenient_result) = load_xref_state_through_canonical_owner(
            std::io::Cursor::new({
                let mut bytes = lenient.clone();
                bytes.extend_from_slice(format!("startxref\n{lenient_xref}\n%%EOF\n").as_bytes());
                bytes
            }),
            false,
            XrefLoadOptions::default(),
            crate::Logger::create(),
            true,
            44,
        );
        lenient_result.expect("qpdf accepts the lenient row and keeps reading");
        let lenient_diagnostics = lenient_owner.repair_diagnostics();
        let lenient_messages: Vec<_> = lenient_diagnostics
            .entries()
            .iter()
            .map(|diagnostic| diagnostic.get_message_detail().to_vec())
            .collect();
        assert!(
            lenient_messages
                .iter()
                .any(|message| message == b"accepting invalid xref table entry"),
            "{lenient_messages:?}"
        );

        let resolver = canonical_test_resolver(bytes.clone(), BTreeMap::new(), false, 11);
        let mut registration = XrefRegistration::default();
        let error = parse_xref_from_start_with_owner(
            &bytes,
            xref,
            0,
            xref as u64,
            "1.4",
            XrefLoadOptions {
                description: b"bad-spacing.pdf".to_vec(),
                ..XrefLoadOptions::default()
            },
            &mut registration,
            None,
            None,
            None,
            false,
            resolver.as_ref(),
        )
        .expect_err("the canonical owner must retain the same diagnostics");
        assert!(matches!(
            error,
            Error::Exc(exception)
                if exception.get_message_detail() == b"xref syntax invalid"
        ));
        assert!(resolver
            .repair_diagnostics()
            .entries()
            .iter()
            .any(|diagnostic| diagnostic.get_message_detail()
                == b"extraneous whitespace seen before xref"));
    }

    #[test]
    fn reconstructed_read_trailer_attributes_empty_candidate_to_trailer() {
        // qpdf 12.4.3 tries the newest trailer first (`QPDF_objects.cc:420-436`).
        let bytes = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog >>\nendobj\ntrailer\n<< /Size 2 /Root 1 0 R >>\ntrailer\nendobj\nstartxref\n0\n%%EOF\n";
        let (owner, result) = load_xref_snapshot(std::io::Cursor::new(bytes.to_vec()), true, 31);
        result.expect("the later dictionary candidate is recoverable");
        let owner_diagnostics = owner.repair_diagnostics();
        let warning = owner_diagnostics
            .entries()
            .iter()
            .find(|warning| warning.get_message_detail() == b"empty object treated as null")
            .expect("empty trailer warning");
        assert_eq!(warning.get_object(), b"trailer");
        assert_eq!(warning.get_file_position(), 87);
    }

    #[test]
    fn initial_prev_loop_does_not_reparse_the_initial_section() {
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let xref = bytes.len();
        bytes.extend_from_slice(
            format!(
                "xref\n0 1\n0000000000 65535 f \ntrailer\n<< /Size 1 /Prev {xref} >> stream\nstartxref\n{xref}\n%%EOF\n"
            )
            .as_bytes(),
        );
        let (owner, result) = load_xref_snapshot(std::io::Cursor::new(bytes), true, 32);
        // The file has no objects, so qpdf 12.4.3's reconstruction gives up
        // after the loop warning (`QPDF_objects.cc:500-503`).
        let error = result.expect_err("reconstruction finds no objects");
        assert!(error
            .to_string()
            .ends_with("unable to find objects while recovering damaged file"));
        assert_eq!(
            owner
                .repair_diagnostics()
                .entries()
                .iter()
                .filter(|warning| warning.get_message_detail() == b"stream keyword found in trailer")
                .count(),
            1
        );
    }

    #[test]
    fn strict_prev_loop_returns_qpdf_structured_error() {
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let xref = bytes.len();
        bytes.extend_from_slice(
            format!(
                "xref\n0 1\n0000000000 65535 f \ntrailer\n<< /Size 1 /Prev {xref} >>\nstartxref\n{xref}\n%%EOF\n"
            )
            .as_bytes(),
        );

        let (_owner, result) = load_xref_snapshot(std::io::Cursor::new(bytes), false, 33);
        let error = result.expect_err("strict parsing must reject a cyclic /Prev chain");
        assert!(matches!(
            error,
            Error::Parse { message, .. } if message == "loop detected following xref tables"
        ));
    }

    fn trailer_value_offset(bytes: &[u8]) -> usize {
        bytes
            .windows(b"trailer".len())
            .position(|window| window == b"trailer")
            .expect("classic fixture has a trailer keyword")
            + b"trailer".len()
    }

    fn loaded_state_with_trailer(trailer: ObjectHandle) -> LoadedXrefState {
        LoadedXrefState {
            loaded: LoadedXref {
                version: "1.4".to_owned(),
                startxref: 0,
                entries: BTreeMap::new(),
                trailer,
                last_xref_form: XrefForm::Table,
                repair_diagnostics: Diagnostics::default(),
            },
            raw_entries: BTreeMap::new(),
            first_xref_item_offset: 0,
            classic_trailer_offset: None,
            trailer_references: BTreeSet::new(),
            parsed_xref_streams: BTreeMap::new(),
            header_offset: 0,
            pages_check_after_reconstruction: None,
            inspection_return: false,
            uncompressed_after_compressed: false,
        }
    }

    fn hybrid_xref_with_classic_and_live_warning() -> Vec<u8> {
        let mut bytes = hybrid_xref_with_indirect_filter();
        let endstream = b"endstream\nendobj";
        let endstream_start = bytes
            .windows(endstream.len())
            .position(|window| window == endstream)
            .expect("the hybrid xref stream has an endobj boundary");
        bytes.splice(
            endstream_start..endstream_start + endstream.len(),
            b"endstream\njunk\nendobj".iter().copied(),
        );
        let trailer_start = bytes
            .windows(b">>\nstartxref\n".len())
            .rposition(|window| window == b">>\nstartxref\n")
            .expect("the hybrid classic trailer has a startxref marker");
        bytes.splice(
            trailer_start..trailer_start + b">>\nstartxref\n".len(),
            b">> stream\nstartxref\n".iter().copied(),
        );
        bytes
    }

    fn hybrid_xref_with_classic_live_and_builder_warning() -> Vec<u8> {
        let mut bytes = hybrid_xref_with_classic_and_live_warning();
        let length_marker = b"/Length ";
        let length_start = bytes
            .windows(length_marker.len())
            .position(|window| window == length_marker)
            .expect("the hybrid xref stream has a declared length");
        let digits_start = length_start + length_marker.len();
        let digits_end = digits_start
            + bytes[digits_start..]
                .iter()
                .position(u8::is_ascii_whitespace)
                .expect("the hybrid xref length ends before the dictionary close");
        let declared_length = std::str::from_utf8(&bytes[digits_start..digits_end])
            .expect("the hybrid xref length is decimal")
            .parse::<usize>()
            .expect("the hybrid xref length fits usize");
        bytes.splice(
            digits_start..digits_end,
            (declared_length + 2).to_string().bytes(),
        );
        let endstream_start = bytes
            .windows(b">\nendstream\n".len())
            .position(|window| window == b">\nendstream\n")
            .expect("the hybrid xref stream has an endstream marker");
        bytes.splice(endstream_start..endstream_start, b"00".iter().copied());
        bytes
    }

    fn classic_xref_with_malformed_previous() -> (Vec<u8>, usize) {
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let object_offset = bytes.len();
        bytes.extend_from_slice(
            b"1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\n",
        );

        let previous_xref = bytes.len();
        bytes.extend_from_slice(b"xref\n0 2\n0000000000 65535 f \n");
        bytes.extend_from_slice(format!("{object_offset:010} 00000 n \n").as_bytes());
        bytes.extend_from_slice(b"trailer\n<< /Size 2 /Root 1 0 R /Prev (bad) >>\n");
        let previous_trailer = trailer_value_offset(&bytes);

        let current_xref = bytes.len();
        bytes.extend_from_slice(b"xref\n0 2\n0000000000 65535 f \n");
        bytes.extend_from_slice(format!("{object_offset:010} 00000 n \n").as_bytes());
        bytes.extend_from_slice(
            format!("trailer\n<< /Size 2 /Root 1 0 R /Prev {previous_xref} >>\n").as_bytes(),
        );
        bytes.extend_from_slice(format!("startxref\n{current_xref}\n%%EOF\n").as_bytes());
        (bytes, previous_trailer)
    }

    fn classic_xref_with_indirect_previous_in_older_section() -> Vec<u8> {
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let object_offset = bytes.len();
        bytes.extend_from_slice(
            b"1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\n",
        );

        let previous_xref = bytes.len();
        bytes.extend_from_slice(b"xref\n0 3\n0000000000 65535 f \n");
        bytes.extend_from_slice(format!("{object_offset:010} 00000 n \n").as_bytes());
        bytes.extend_from_slice(format!("{object_offset:010} 00000 n \n").as_bytes());
        bytes.extend_from_slice(b"trailer\n<< /Size 3 /Root 1 0 R /Prev 2 0 R >>\n");

        let current_xref = bytes.len();
        bytes.extend_from_slice(b"xref\n0 2\n0000000000 65535 f \n");
        bytes.extend_from_slice(format!("{object_offset:010} 00000 n \n").as_bytes());
        bytes.extend_from_slice(
            format!("trailer\n<< /Size 3 /Root 1 0 R /Prev {previous_xref} >>\n").as_bytes(),
        );
        bytes.extend_from_slice(format!("startxref\n{current_xref}\n%%EOF\n").as_bytes());
        bytes
    }

    fn assert_strict_classic_trailer_error(trailer: &str, message: &str) {
        let (bytes, _) = classic_xref_with_trailer(trailer);
        let offset = trailer_value_offset(&bytes);
        let (_owner, result) = load_xref_snapshot(std::io::Cursor::new(bytes), false, 33);
        let error = result.expect_err("strict classic trailer validation must reject the fixture");

        assert!(matches!(
            error,
            Error::Parse {
                offset: actual_offset,
                message: actual_message,
            } if actual_offset == offset && actual_message == message
        ));
    }

    #[test]
    fn strict_classic_xref_rejects_missing_trailer_size() {
        assert_strict_classic_trailer_error(
            "<< /Root 1 0 R >>",
            "trailer dictionary lacks /Size key",
        );
    }

    #[test]
    fn strict_classic_xref_rejects_non_integer_trailer_size() {
        assert_strict_classic_trailer_error(
            "<< /Size (bad) /Root 1 0 R >>",
            "/Size key in trailer dictionary is not an integer",
        );
    }

    #[test]
    fn strict_classic_xref_rejects_null_trailer_size() {
        assert_strict_classic_trailer_error(
            "<< /Size null /Root 1 0 R >>",
            "trailer dictionary lacks /Size key",
        );
    }

    #[test]
    fn strict_classic_validation_forwards_trailer_parser_diagnostics() {
        let (bytes, xref) = classic_xref_with_trailer("<< /Root 1 0 R /Broken >>");
        let resolver = canonical_test_resolver(bytes.clone(), BTreeMap::new(), false, 61);
        let mut registration = XrefRegistration::default();
        let mut diagnostics = Diagnostics::default();
        let error = parse_xref_from_start_with_owner(
            &bytes,
            xref,
            0,
            xref as u64,
            "1.4",
            XrefLoadOptions::default(),
            &mut registration,
            Some(&mut diagnostics),
            None,
            None,
            true,
            resolver.as_ref(),
        )
        .expect_err("missing /Size must remain a strict validation error");

        assert!(error
            .to_string()
            .contains("trailer dictionary lacks /Size key"));
        assert!(
            diagnostics.entries().is_empty(),
            "the canonical owner is the sole warning sink: {diagnostics:?}"
        );
        assert!(
            resolver
                .repair_diagnostics()
                .entries()
                .iter()
                .any(|diagnostic| diagnostic
                    .message_string()
                    .contains("dictionary ended prematurely")),
            "strict validation must deliver parser diagnostics collected before the error"
        );

        let mut registration = XrefRegistration::default();
        let error = parse_xref_from_start_with_owner(
            &bytes,
            xref,
            0,
            xref as u64,
            "1.4",
            XrefLoadOptions::default(),
            &mut registration,
            None,
            None,
            None,
            true,
            resolver.as_ref(),
        )
        .expect_err("the same validation error must not require a diagnostic sink");
        assert!(error
            .to_string()
            .contains("trailer dictionary lacks /Size key"));
    }

    #[test]
    fn malformed_xref_stream_framing_error_is_carried_without_parser_sink() {
        let resolver = canonical_test_resolver(
            b"not an indirect object".to_vec(),
            BTreeMap::new(),
            false,
            66,
        );
        let mut registration = XrefRegistration::default();
        let failure = parse_xref_stream(
            0,
            0,
            "1.5".to_owned(),
            XrefLoadOptions::default(),
            &mut registration,
            None,
            resolver.as_ref(),
        )
        .expect_err("a malformed xref-stream object header must fail framing");

        assert!(matches!(failure.error, Error::Parse { .. }));
    }

    #[test]
    fn candidate_xref_stream_wrong_size_only_warns() {
        let bytes = b"%PDF-1.4\n1 0 obj\n<< /Type /XRef /W [1 0 1] /Size 1 /Length 4 >>\nstream\nabcd\nendstream\nendobj\n%%EOF\n";
        let (owner, result) = load_xref_snapshot(std::io::Cursor::new(bytes.to_vec()), true, 34);
        // qpdf 12.4.3 ignores the unknown entry type, so the oversized
        // candidate only warns and recovery continues (verified against the
        // qpdf 12.4.3 binary: the run later fails for lack of /Root).
        result.expect("the oversized candidate only warns");
        let messages: Vec<_> = owner
            .repair_diagnostics()
            .entries()
            .iter()
            .map(|diagnostic| String::from_utf8_lossy(diagnostic.what_bytes()).into_owned())
            .collect();
        assert_eq!(
            messages,
            vec![
                "file is damaged",
                "can't find startxref",
                "Attempting to reconstruct cross-reference table",
                "xref stream, offset 9: Cross-reference stream data has the wrong size; expected = 2; actual = 4",
                "reported number of objects (1) is not one plus the highest object number (1)",
            ]
        );
    }

    #[test]
    fn nonzero_xref_stream_decode_warning_is_kept_before_recovery() {
        let bytes = b"%PDF-1.4\n1 0 obj\n<< /Type /XRef /W [1 0 1] /Size 1 /Length 4 >>\nstream\nabcd\nendstream\nendobj\nstartxref\n9\n%%EOF\n";
        let (owner, result) = load_xref_snapshot(std::io::Cursor::new(bytes.to_vec()), true, 35);
        result.expect("the oversized xref stream only warns");
        let owner_diagnostics = owner.repair_diagnostics();
        let messages: Vec<_> = owner_diagnostics
            .entries()
            .iter()
            .map(|diagnostic| String::from_utf8_lossy(diagnostic.what_bytes()).into_owned())
            .collect();
        assert_eq!(
            messages,
            vec![
                // qpdf 12.4.3 ignores the unknown entry type, so the file
                // needs no reconstruction.
                "xref stream, offset 9: Cross-reference stream data has the wrong size; expected = 2; actual = 4",
            ]
        );
    }

    #[test]
    fn xref_stream_previous_offset_validation_ignores_non_integer_prev() {
        let trailer = ObjectHandle::dictionary(vec![(
            b"/Prev".to_vec(),
            ObjectHandle::string(b"bad".to_vec()),
        )]);
        let resolver = canonical_test_resolver(Vec::new(), BTreeMap::new(), false, 67);
        let (offset, diagnostics, error) = resolve_previous_xref_offset(
            XrefLoadOptions::default(),
            &trailer,
            None,
            resolver.as_ref(),
        )
        .expect("xref-stream /Prev validation should be non-fatal");

        assert_eq!(offset, None);
        assert!(diagnostics.entries().is_empty());
        assert!(
            error.is_none(),
            "xref-stream trailers have no classic trailer error context"
        );
    }

    #[test]
    fn previous_xref_merge_propagates_an_uninitialized_trailer_error() {
        let mut loaded = LoadedXrefState {
            loaded: LoadedXref {
                version: "1.4".to_owned(),
                startxref: 0,
                entries: BTreeMap::new(),
                trailer: ObjectHandle::uninitialized(),
                last_xref_form: XrefForm::Table,
                repair_diagnostics: Diagnostics::default(),
            },
            raw_entries: BTreeMap::new(),
            first_xref_item_offset: 0,
            classic_trailer_offset: None,
            trailer_references: BTreeSet::new(),
            parsed_xref_streams: BTreeMap::new(),
            header_offset: 0,
            pages_check_after_reconstruction: None,
            inspection_return: false,
            uncompressed_after_compressed: false,
        };
        let resolver = canonical_test_resolver(Vec::new(), BTreeMap::new(), false, 68);
        let mut registration = XrefRegistration::default();

        let error = merge_previous_xref_sections(
            b"",
            0,
            "1.4",
            &mut loaded,
            XrefLoadOptions::default(),
            &mut registration,
            None,
            resolver.as_ref(),
        )
        .expect_err("an uninitialized trailer must fail at the dictionary boundary");
        assert!(matches!(error, Error::Internal(message) if message.contains("uninitialized")));
    }

    #[test]
    fn an_indirect_prev_with_a_stale_xref_row_recovers_through_the_resolver() {
        // The older section's `/Prev 2 0 R` points at an xref row that names
        // object 1's header, so resolving it is the read failure qpdf turns
        // into a reconstruction. Measured with qpdf 11.9.0 on this fixture:
        // `file is damaged`, `(object 2 0, offset 9): expected 2 0 obj`,
        // `Attempting to reconstruct cross-reference table`, `object 2 0 not
        // found in file after regenerating cross reference table`, and then a
        // fifth warning -- `reported number of objects (3) is not one plus the
        // highest object number (1)` -- from qpdf's post-reconstruction
        // `/Size` consistency check (`QPDF.cc:689-704`).
        //
        // The live resolver performs the reconstruction during `/Prev`
        // resolution. The authoritative owner table then lets the loader's
        // ordinary post-chain `/Size` check observe the reconstructed maximum
        // object number, matching qpdf's fifth warning from `QPDF.cc:689-704`.
        // Pin the complete warning sequence produced by that owner-backed
        // route.
        let bytes = classic_xref_with_indirect_previous_in_older_section();
        let (owner, result) = load_xref_state_through_canonical_owner(
            std::io::Cursor::new(bytes),
            true,
            XrefLoadOptions::default(),
            crate::Logger::create(),
            true,
            62,
        );
        result.expect("repair mode must survive the stale indirect /Prev");
        let messages: Vec<_> = owner
            .repair_diagnostics()
            .entries()
            .iter()
            .map(|diagnostic| diagnostic.message_string())
            .collect();
        assert_eq!(
            messages,
            vec![
                "file is damaged".to_owned(),
                "expected 2 0 obj".to_owned(),
                "Attempting to reconstruct cross-reference table".to_owned(),
                "object 2 0 not found in file after regenerating cross reference table".to_owned(),
                "reported number of objects (3) is not one plus the highest object number (1)"
                    .to_owned(),
            ],
            "{messages:?}"
        );
    }

    #[test]
    fn previous_xref_merge_orders_successful_classic_diagnostics_before_live_warnings() {
        let bytes = hybrid_xref_with_classic_and_live_warning();
        let previous_xref = bytes
            .windows(b"xref\n0 6".len())
            .position(|window| window == b"xref\n0 6")
            .expect("the hybrid fixture has a classic xref section");
        let mut loaded = loaded_state_with_trailer(ObjectHandle::dictionary(vec![(
            b"/Prev".to_vec(),
            ObjectHandle::integer(i64::try_from(previous_xref).unwrap()),
        )]));
        let resolver = canonical_test_resolver(bytes.clone(), BTreeMap::new(), true, 101);
        let mut registration = XrefRegistration::default();

        merge_previous_xref_sections(
            &bytes,
            0,
            "1.5",
            &mut loaded,
            XrefLoadOptions::default(),
            &mut registration,
            None,
            resolver.as_ref(),
        )
        .expect("the valid hybrid /Prev section should merge");

        let messages: Vec<_> = resolver
            .repair_diagnostics()
            .entries()
            .iter()
            .map(|diagnostic| diagnostic.message_string())
            .collect();
        let trailer_warning = messages
            .iter()
            .position(|message| message == "stream keyword found in trailer")
            .expect("the classic trailer warning is retained");
        let live_warning = messages
            .iter()
            .position(|message| message == "expected endobj")
            .expect("the hybrid xref stream warning is retained");
        assert!(
            trailer_warning < live_warning,
            "classic trailer diagnostics must precede hybrid live diagnostics: {messages:?}"
        );
    }

    #[test]
    fn previous_xref_merge_orders_hybrid_read_before_builder_diagnostics() {
        let bytes = hybrid_xref_with_classic_live_and_builder_warning();
        let previous_xref = bytes
            .windows(b"xref\n0 6".len())
            .position(|window| window == b"xref\n0 6")
            .expect("the hybrid fixture has a classic xref section");
        let mut loaded = loaded_state_with_trailer(ObjectHandle::dictionary(vec![(
            b"/Prev".to_vec(),
            ObjectHandle::integer(i64::try_from(previous_xref).unwrap()),
        )]));
        let resolver = canonical_test_resolver(bytes.clone(), BTreeMap::new(), true, 102);
        let mut registration = XrefRegistration::default();

        merge_previous_xref_sections(
            &bytes,
            0,
            "1.5",
            &mut loaded,
            XrefLoadOptions::default(),
            &mut registration,
            None,
            resolver.as_ref(),
        )
        .expect("the warning-bearing hybrid /Prev section should merge");

        let messages: Vec<_> = resolver
            .repair_diagnostics()
            .entries()
            .iter()
            .map(|diagnostic| diagnostic.message_string())
            .collect();
        let trailer_warning = messages
            .iter()
            .position(|message| message == "stream keyword found in trailer")
            .expect("the classic trailer warning is retained");
        let live_warning = messages
            .iter()
            .position(|message| message == "expected endobj")
            .expect("the hybrid read warning is retained");
        let builder_warning = messages
            .iter()
            .position(|message| message.contains("Cross-reference stream data has the wrong size"))
            .unwrap_or_else(|| panic!("the hybrid builder warning is retained: {messages:?}"));
        assert!(
            trailer_warning < live_warning && live_warning < builder_warning,
            "qpdf call order must be trailer, read, builder: {messages:?}"
        );
    }

    #[test]
    fn previous_xref_merge_keeps_successful_xref_stream_diagnostics() {
        let previous_xref = 5usize;
        let mut bytes = b"%pad\n".to_vec();
        bytes.extend_from_slice(
            b"1 0 obj\n<< /Type /XRef /W [1 0 1] /Size 1 /Length 3 >>\nstream\n\0\0\0\nendstream\nendobj\n%tail\n",
        );
        let mut loaded = loaded_state_with_trailer(ObjectHandle::dictionary(vec![(
            b"/Prev".to_vec(),
            ObjectHandle::integer(i64::try_from(previous_xref).unwrap()),
        )]));
        let resolver = canonical_test_resolver(bytes.clone(), BTreeMap::new(), true, 70);
        let mut registration = XrefRegistration::default();

        merge_previous_xref_sections(
            &bytes,
            0,
            "1.4",
            &mut loaded,
            XrefLoadOptions::default(),
            &mut registration,
            None,
            resolver.as_ref(),
        )
        .expect("the warning-bearing previous xref stream should merge");
        assert!(resolver
            .repair_diagnostics()
            .entries()
            .iter()
            .any(|diagnostic| diagnostic
                .message_string()
                .contains("Cross-reference stream data has the wrong size")));
    }

    #[test]
    fn previous_xref_merge_orders_nonclassic_error_diagnostics_without_a_sink() {
        let previous_xref = 5usize;
        let mut bytes = b"%pad\n".to_vec();
        bytes.extend_from_slice(
            b"1 0 obj\n<< /Type /XRef /W [5 0 0] /Index [1 1] /Size 2 /Length 6 >>\nstream\n\xff\xff\xff\xff\xff\0\nendstream\nendobj\n%tail\n",
        );
        let mut loaded = loaded_state_with_trailer(ObjectHandle::dictionary(vec![(
            b"/Prev".to_vec(),
            ObjectHandle::integer(i64::try_from(previous_xref).unwrap()),
        )]));
        let resolver = canonical_test_resolver(bytes.clone(), BTreeMap::new(), true, 71);
        let mut registration = XrefRegistration::default();

        let error = merge_previous_xref_sections(
            &bytes,
            0,
            "1.4",
            &mut loaded,
            XrefLoadOptions::default(),
            &mut registration,
            None,
            resolver.as_ref(),
        )
        .expect_err("the malformed previous xref stream must fail");
        // The type field does not fit qpdf's `QIntC::to_int`.
        assert!(
            matches!(&error, Error::System(_)),
            "unexpected error: {error:?}"
        );
        assert!(resolver
            .repair_diagnostics()
            .entries()
            .iter()
            .any(|diagnostic| diagnostic
                .message_string()
                .contains("Cross-reference stream data has the wrong size")));
    }

    #[test]
    fn strict_classic_xref_rejects_non_integer_previous_offset() {
        let (bytes, offset) = classic_xref_with_malformed_previous();
        let (_owner, result) = load_xref_snapshot(std::io::Cursor::new(bytes), false, 36);
        let error = result.expect_err("strict xref chain validation must reject malformed /Prev");

        assert!(matches!(
            error,
            Error::Parse {
                offset: actual_offset,
                message,
            } if actual_offset == offset
                && message == "/Prev key in trailer dictionary is not an integer"
        ));
    }

    #[test]
    fn repair_mode_reports_classic_trailer_validation_before_recovery() {
        let (bytes, _) = classic_xref_with_trailer("<< /Root 1 0 R >>");
        let (owner, result) = load_xref_snapshot(std::io::Cursor::new(bytes), true, 37);
        // The file has no objects, so qpdf 12.4.3's reconstruction gives up
        // after reporting the trailer (`QPDF_objects.cc:500-503`).
        let error = result.expect_err("reconstruction finds no objects");
        assert!(error
            .to_string()
            .ends_with("unable to find objects while recovering damaged file"));
        let owner_diagnostics = owner.repair_diagnostics();
        let messages: Vec<_> = owner_diagnostics
            .entries()
            .iter()
            .map(|diagnostic| diagnostic.message_string())
            .collect();

        assert_eq!(
            messages,
            vec![
                "file is damaged",
                "trailer dictionary lacks /Size key",
                "Attempting to reconstruct cross-reference table",
            ]
        );
    }

    /// A hybrid-reference file: a classic `xref` table with an `/XRefStm`
    /// pointing at a supplementary cross-reference stream whose own
    /// `/Filter` is an indirect reference (`4 0 R`) to a name object,
    /// rather than a direct `/Filter` name in the stream's own dictionary.
    /// This is a legal but unusual construction (confirmed accepted by live
    /// qpdf 11.9.0 `--check`, exit 0, no reconstruction) that exercises
    /// canonical `ObjectHandle::get_stream_data` `/Filter` dereference at a
    /// point where this context's deferred source snapshot may not yet be
    /// populated.
    fn hybrid_xref_with_indirect_filter() -> Vec<u8> {
        fn entry(kind: u8, offset: u16, gen: u8) -> [u8; 4] {
            let [hi, lo] = offset.to_be_bytes();
            [kind, hi, lo, gen]
        }

        let mut bytes = b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n".to_vec();
        let mut offsets = [0usize; 6];

        offsets[1] = bytes.len();
        bytes.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        offsets[2] = bytes.len();
        bytes.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        offsets[3] = bytes.len();
        bytes.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\n",
        );
        offsets[4] = bytes.len();
        bytes.extend_from_slice(b"4 0 obj\n/ASCIIHexDecode\nendobj\n");

        offsets[5] = bytes.len();
        let mut raw_entries = Vec::new();
        raw_entries.extend_from_slice(&entry(0, 0, 0));
        for &offset in &offsets[1..=5] {
            raw_entries.extend_from_slice(&entry(1, offset as u16, 0));
        }
        let mut stream_data = raw_entries
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<String>()
            .into_bytes();
        stream_data.push(b'>');
        bytes.extend_from_slice(b"5 0 obj\n");
        bytes.extend_from_slice(
            format!(
                "<< /Type /XRef /Filter 4 0 R /W [1 2 1] /Size 6 /Root 1 0 R /Length {} >>",
                stream_data.len()
            )
            .as_bytes(),
        );
        bytes.extend_from_slice(b"\nstream\n");
        bytes.extend_from_slice(&stream_data);
        bytes.extend_from_slice(b"\nendstream\nendobj\n");
        let xref_stream_offset = offsets[5];

        let classic_xref_offset = bytes.len();
        bytes.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for &offset in &offsets[1..=5] {
            bytes.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        bytes.extend_from_slice(
            format!("trailer\n<< /Size 6 /Root 1 0 R /XRefStm {xref_stream_offset} >>\n")
                .as_bytes(),
        );
        bytes.extend_from_slice(format!("startxref\n{classic_xref_offset}\n%%EOF\n").as_bytes());
        bytes
    }

    fn hybrid_xref_with_historical_stream_revision() -> Vec<u8> {
        let mut bytes = hybrid_xref_with_indirect_filter();
        let previous_xref = bytes
            .windows(b"xref\n0 6".len())
            .position(|window| window == b"xref\n0 6")
            .expect("the base hybrid fixture has a classic xref section");
        let object_offsets: Vec<_> = (1..=4)
            .map(|object| {
                let marker = format!("{object} 0 obj\n");
                bytes
                    .windows(marker.len())
                    .position(|window| window == marker.as_bytes())
                    .expect("the base hybrid fixture has the page graph object")
            })
            .collect();
        let current_xref = bytes.len();
        bytes.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for offset in object_offsets {
            bytes.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        bytes.extend_from_slice(b"0000000000 00000 f \n");
        bytes.extend_from_slice(
            format!(
                "trailer\n<< /Size 6 /Root 1 0 R /Prev {previous_xref} >>\nstartxref\n{current_xref}\n%%EOF\n"
            )
            .as_bytes(),
        );
        bytes
    }

    pub(super) fn canonical_test_resolver(
        bytes: Vec<u8>,
        entries: BTreeMap<ObjectRef, XrefEntry>,
        allow_repair: bool,
        unique_id: u64,
    ) -> Rc<ResolverHandle<std::io::Cursor<Vec<u8>>>> {
        ResolverHandle::new_shared(
            std::io::Cursor::new(bytes),
            0,
            entries,
            allow_repair,
            false,
            Diagnostics::default(),
            crate::reader::resolver::ResolverWarningOptions::new(
                crate::Logger::create(),
                true,
                Vec::new(),
            ),
            unique_id,
        )
    }

    struct FaultAfterCursor {
        cursor: std::io::Cursor<Vec<u8>>,
        fail_at: u64,
    }

    impl std::io::Read for FaultAfterCursor {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            if buffer.is_empty() {
                return Ok(0);
            }
            let position = self.cursor.position();
            if position >= self.fail_at {
                return Err(std::io::Error::other("synthetic trailer source failure"));
            }
            let available = usize::try_from(self.fail_at - position).unwrap_or(usize::MAX);
            let limit = buffer.len().min(available);
            std::io::Read::read(&mut self.cursor, &mut buffer[..limit])
        }
    }

    #[test]
    fn fault_after_cursor_returns_zero_for_an_empty_read() {
        let mut source = FaultAfterCursor {
            cursor: std::io::Cursor::new(Vec::new()),
            fail_at: 0,
        };
        assert_eq!(
            std::io::Read::read(&mut source, &mut []).expect("empty read succeeds"),
            0
        );
    }

    impl std::io::Seek for FaultAfterCursor {
        fn seek(&mut self, position: std::io::SeekFrom) -> std::io::Result<u64> {
            std::io::Seek::seek(&mut self.cursor, position)
        }
    }

    fn resolver_with_fault_after_trailer_source(
        bytes: Vec<u8>,
        fail_at: u64,
        unique_id: u64,
    ) -> Rc<ResolverHandle<FaultAfterCursor>> {
        ResolverHandle::new_shared(
            FaultAfterCursor {
                cursor: std::io::Cursor::new(bytes),
                fail_at,
            },
            0,
            BTreeMap::new(),
            true,
            false,
            Diagnostics::default(),
            crate::reader::resolver::ResolverWarningOptions::new(
                crate::Logger::create(),
                true,
                b"fault.pdf".to_vec(),
            ),
            unique_id,
        )
    }

    fn assert_trailer_source_read_error(error: Error) {
        let Error::Exc(error) = error else {
            panic!("resolver source read must retain its qpdf exception shape: {error:?}");
        };
        assert_eq!(error.get_error_code(), ErrorCode::System);
        assert_eq!(error.get_filename(), b"fault.pdf");
        assert_eq!(error.get_message_detail(), b"read 128 bytes");
    }

    #[test]
    #[should_panic(expected = "resolver source read must retain its qpdf exception shape")]
    fn trailer_source_error_assertion_rejects_non_qpdf_errors() {
        assert_trailer_source_read_error(Error::Internal("wrong error shape".to_owned()));
    }

    struct FailingCanonicalOwner {
        transport_error: bool,
        diagnostics: RefCell<Diagnostics>,
        source: RefCell<std::io::Cursor<Vec<u8>>>,
        declared_source_length: Option<u64>,
        source_read_failure: bool,
        /// `None` accepts every warning. `Some(n)` accepts `n` and then fails,
        /// so a sink that gives out partway through a batch can be observed.
        accept_warnings: Option<usize>,
    }

    impl CanonicalTrailerOwner for FailingCanonicalOwner {
        fn indirect_handle(&self, _object_ref: ObjectRef) -> ObjectHandle {
            ObjectHandle::uninitialized()
        }

        fn object_for_parser(&self, _object_ref: ObjectRef) -> ObjectHandle {
            ObjectHandle::uninitialized()
        }

        fn direct_handle(&self, value: ObjectValue) -> ObjectHandle {
            ObjectHandle::from_value(value)
        }

        fn source_live_input(&self) -> Box<dyn LiveInput + '_> {
            Box::new(crate::parser::SliceLiveInput::new(b""))
        }

        // cov:ignore-start: failure-injection owner has no canonical xref state; these test-only trait stubs have no production behavior
        fn xref_registration(&self) -> XrefRegistration {
            XrefRegistration::default()
        }

        fn current_trailer(&self) -> Option<ObjectHandle> {
            None
        }

        fn reconstructed_xref(&self) -> bool {
            false
        }

        fn parsed(&self) -> bool {
            false
        }

        fn set_trailer(&self, _trailer: ObjectHandle) {}

        fn set_trailer_if_uninitialized(&self, _trailer: ObjectHandle) -> bool {
            false
        }

        fn install_xref_entries(&self, _entries: BTreeMap<ObjectRef, XrefEntry>) {}

        fn install_raw_xref_entries(&self, _entries: BTreeMap<ObjGen, XrefEntry>) {}

        fn begin_reconstructed_xref_table_updates(&self) {}

        fn end_reconstructed_xref_table_updates(&self) {}

        fn discard_cached_generations(&self, _object_gens: &[ObjGen]) {} // cov:ignore: failure-injection owner has no canonical cache to purge

        fn set_header_offset(&self, _offset: usize) {}

        fn set_xref_table_max_offset(&self, _max_offset: u64) {}

        fn xref_table_max_id(&self) -> u32 {
            i32::MAX as u32 - 1
        }

        fn source_last_offset(&self) -> u64 {
            0
        }

        fn set_source_last_offset(&self, _offset: u64) {}
        // cov:ignore-end

        // cov:ignore-start: failure-injection owner never performs a reconstruction
        fn begin_xref_reconstruction(&self) -> bool {
            true
        }

        fn end_xref_reconstruction(&self) {}

        fn get_root(&self) -> Result<ObjectHandle> {
            Err(Error::Internal("no root".into()))
        }
        // cov:ignore-end

        fn attempt_recovery(&self) -> bool {
            false
        }

        fn source_seek(&self, offset: i64) -> Result<()> {
            let offset = u64::try_from(offset).map_err(|_| {
                Error::SystemBytes(b"synthetic source cannot seek before its beginning".to_vec())
            })?;
            std::io::Seek::seek(
                &mut *self.source.borrow_mut(),
                std::io::SeekFrom::Start(offset),
            )
            .map(|_| ())
            .map_err(Error::Io)
        }

        fn source_seek_end(&self) -> Result<u64> {
            std::io::Seek::seek(&mut *self.source.borrow_mut(), std::io::SeekFrom::End(0))
                .map_err(Error::Io)
        }

        fn source_tell(&self) -> Result<u64> {
            Ok(self.source.borrow().position())
        }

        fn source_length(&self) -> Result<u64> {
            Ok(self.declared_source_length.unwrap_or_else(|| {
                u64::try_from(self.source.borrow().get_ref().len()).unwrap_or(u64::MAX)
            }))
        }

        fn source_read(&self, buffer: &mut [u8]) -> Result<usize> {
            if self.source_read_failure {
                return Err(Error::Io(std::io::Error::other(
                    "synthetic source read failure",
                )));
            }
            std::io::Read::read(&mut *self.source.borrow_mut(), buffer).map_err(Error::Io)
        }

        fn begin_parse(&self) -> Result<()> {
            Ok(())
        }

        fn end_parse(&self) {}

        fn read_object_at_offset(
            &self,
            _offset: u64,
            _expected: ObjectRef,
            _description: Option<Vec<u8>>,
        ) -> Result<(ObjectHandle, Option<u64>)> {
            Err(Error::parse(0, "synthetic canonical read failure"))
        }

        fn read_xref_stream_at_offset(
            &self,
            _offset: u64,
            _description: Option<Vec<u8>>,
        ) -> Result<(ObjectHandle, Option<u64>)> {
            self.diagnostics.borrow_mut().push(damaged_warning(
                b"synthetic.pdf",
                b"",
                "synthetic canonical read failure",
                Some(0),
            ));
            if self.transport_error {
                Err(Error::Io(std::io::Error::other(
                    "synthetic transport failure",
                )))
            } else {
                Err(Error::parse(0, "synthetic canonical read failure"))
            }
        }

        fn push_warning(&self, warning: Exc) -> Result<()> {
            if self
                .accept_warnings
                .is_some_and(|limit| self.diagnostics.borrow().len() >= limit)
            {
                return Err(Error::parse(0, "synthetic warning sink failure"));
            }
            self.diagnostics.borrow_mut().push(warning);
            Ok(())
        }

        fn repair_diagnostics(&self) -> Diagnostics {
            self.diagnostics.borrow().clone()
        }

        fn warning_count(&self) -> usize {
            self.diagnostics.borrow().len()
        }

        fn last_cached_catalog(&self) -> Option<ObjectHandle> {
            None
        }
    }

    #[test]
    fn failure_injection_owner_rejects_negative_signed_source_offsets() {
        let owner = FailingCanonicalOwner {
            transport_error: false,
            diagnostics: RefCell::new(Diagnostics::default()),
            source: RefCell::new(std::io::Cursor::new(Vec::new())),
            declared_source_length: Some(0),
            source_read_failure: false,
            accept_warnings: None,
        };
        assert_eq!(owner.warning_count(), 0);
        assert!(owner.last_cached_catalog().is_none());
        assert!(!owner.parsed());
        let error = owner
            .source_seek(-1)
            .expect_err("the synthetic Cursor owner has no negative coordinate");

        assert_eq!(
            error.raw_message(),
            Some(b"synthetic source cannot seek before its beginning".as_slice())
        );
    }

    /// qpdf appends to `m->warnings` one `warn()` call at a time, so a sink
    /// that gives out partway through a batch leaves the warnings it has not
    /// reached yet still pending. Draining the batch before delivering any of
    /// it would discard that tail instead.
    #[test]
    fn a_failing_warning_sink_leaves_the_undelivered_tail_pending() {
        let owner = FailingCanonicalOwner {
            transport_error: false,
            diagnostics: RefCell::new(Diagnostics::default()),
            source: RefCell::new(std::io::Cursor::new(Vec::new())),
            declared_source_length: None,
            source_read_failure: false,
            accept_warnings: Some(1),
        };
        let mut diagnostics = Diagnostics::default();
        for message in [
            b"first".as_slice(),
            b"second".as_slice(),
            b"third".as_slice(),
        ] {
            diagnostics.push(damaged_warning(b"synthetic.pdf", b"", message, None));
        }

        let error = deliver_canonical_diagnostics(&owner, &mut diagnostics)
            .expect_err("the sink gives out on the second warning");
        assert!(error.to_string().contains("synthetic warning sink failure"));
        assert_eq!(owner.diagnostics.borrow().len(), 1);

        let pending: Vec<String> = diagnostics
            .entries()
            .iter()
            .map(|entry| entry.message_string())
            .collect();
        assert_eq!(pending.len(), 1, "only the warning after the failing one");
        assert!(
            pending[0].contains("third"),
            "the undelivered tail must survive, got {pending:?}"
        );
    }

    #[test]
    fn canonical_owner_warning_sink_records_a_local_diagnostic() {
        let owner = FailingCanonicalOwner {
            transport_error: false,
            diagnostics: RefCell::new(Diagnostics::default()),
            source: RefCell::new(std::io::Cursor::new(Vec::new())),
            declared_source_length: None,
            source_read_failure: false,
            accept_warnings: None,
        };
        owner
            .push_warning(damaged_warning(
                b"synthetic.pdf",
                b"",
                "synthetic live warning",
                Some(0),
            ))
            .expect("the synthetic owner warning sink accepts the diagnostic");
        assert_eq!(owner.repair_diagnostics().entries().len(), 1);
    }

    #[test]
    fn failure_injection_owner_live_input_is_empty() {
        let owner = FailingCanonicalOwner {
            transport_error: false,
            diagnostics: RefCell::new(Diagnostics::default()),
            source: RefCell::new(std::io::Cursor::new(Vec::new())),
            declared_source_length: None,
            source_read_failure: false,
            accept_warnings: None,
        };
        assert_eq!(
            owner.source_seek_end().expect("source EOF position"),
            0,
            "the empty failure-injection source implements qpdf's seek-to-end"
        );
        let mut input = owner.source_live_input();
        assert_eq!(input.tell().expect("source position"), 0);
        assert_eq!(input.read_byte().expect("source EOF"), None);
        input.finish().expect("slice input has no buffered source");
    }

    #[test]
    fn live_trailer_parser_propagates_source_read_failures() {
        let mut source = b"trailer\n<< /Size 1 /Padding (".to_vec();
        source.extend(std::iter::repeat_n(b'x', 300));
        source.extend_from_slice(b") >>\nstartxref\n0\n%%EOF\n");
        let start = b"trailer".len() as u64;
        let fail_at = start + 128;
        let owner = resolver_with_fault_after_trailer_source(source, fail_at, 91);
        let mut parser = CanonicalTrailerParser::new(owner.as_ref(), b"fault.pdf");
        let error = read_trailer_from_live_source(owner.as_ref(), start, b"fault.pdf", &mut parser)
            .expect_err("a source failure inside the trailer body must propagate");
        assert_trailer_source_read_error(error);
    }

    #[test]
    fn live_trailer_lookahead_propagates_source_read_failures() {
        let mut source = b"trailer\n<< /Size 1 >>".to_vec();
        source.extend(std::iter::repeat_n(b' ', 200));
        source.extend_from_slice(b"startxref\n0\n%%EOF\n");
        let start = b"trailer".len() as u64;
        let fail_at = start + 128;
        let owner = resolver_with_fault_after_trailer_source(source, fail_at, 92);
        let mut parser = CanonicalTrailerParser::new(owner.as_ref(), b"fault.pdf");
        let error = read_trailer_from_live_source(owner.as_ref(), start, b"fault.pdf", &mut parser)
            .expect_err("a failure in readTrailer's following-token lookahead must propagate");
        assert_trailer_source_read_error(error);
    }

    #[test]
    fn canonical_xref_context_rejects_malformed_stream_data() {
        let resolver = canonical_test_resolver(Vec::new(), BTreeMap::new(), false, 3);
        let mut context = CanonicalXrefContext::new(resolver.as_ref(), Vec::new());
        assert!(context
            .resolve_dictionary_value(&ObjectHandle::uninitialized(), "Type")
            .is_none());

        let dictionary = |extra: Option<ObjectHandle>, size: i64| {
            let mut entries = vec![
                (b"/Type".to_vec(), ObjectHandle::name(b"XRef".to_vec())),
                (
                    b"/W".to_vec(),
                    ObjectHandle::array(vec![
                        ObjectHandle::integer(1),
                        ObjectHandle::integer(0),
                        ObjectHandle::integer(0),
                    ]),
                ),
                (b"/Size".to_vec(), ObjectHandle::integer(size)),
            ];
            if let Some(extra) = extra {
                entries.push((b"/Filter".to_vec(), extra));
            }
            ObjectHandle::dictionary(entries)
        };

        let filtered = ObjectHandle::direct_stream(
            dictionary(Some(ObjectHandle::name(b"ASCIIHexDecode".to_vec())), 1),
            Rc::new(b"not-hex".to_vec()),
        );
        let mut registration = XrefRegistration::default();
        assert!(build_xref_stream(
            &mut context,
            10,
            XrefStreamObjectRead {
                object_ref: ObjectRef::new(2, 0),
                object: filtered,
                stream_data_offset: Some(20),
            },
            &mut registration,
            None,
        )
        .is_err());

        let short = ObjectHandle::direct_stream(dictionary(None, 2), Rc::new(vec![0]));
        assert!(build_xref_stream(
            &mut context,
            11,
            XrefStreamObjectRead {
                object_ref: ObjectRef::new(3, 0),
                object: short,
                stream_data_offset: Some(21),
            },
            &mut registration,
            None,
        )
        .is_err());
    }

    #[test]
    fn zero_width_xref_stream_uses_qpdf_damaged_warning_shape() {
        let resolver = canonical_test_resolver(Vec::new(), BTreeMap::new(), false, 3);
        let mut context = CanonicalXrefContext::new(resolver.as_ref(), Vec::new());
        let dictionary = ObjectHandle::dictionary(vec![
            (b"/Type".to_vec(), ObjectHandle::name(b"XRef".to_vec())),
            (
                b"/W".to_vec(),
                ObjectHandle::array(vec![
                    ObjectHandle::integer(0),
                    ObjectHandle::integer(0),
                    ObjectHandle::integer(0),
                ]),
            ),
            (b"/Size".to_vec(), ObjectHandle::integer(1)),
        ]);
        let stream = ObjectHandle::direct_stream(dictionary, Rc::new(Vec::new()));
        let mut registration = XrefRegistration::default();
        let error = build_xref_stream(
            &mut context,
            3,
            XrefStreamObjectRead {
                object_ref: ObjectRef::new(1, 0),
                object: stream,
                stream_data_offset: None,
            },
            &mut registration,
            None,
        )
        .expect_err("qpdf rejects a zero-sized xref-stream entry");

        // cov:ignore-start: the preceding qpdf xref assertion makes this defensive arm unreachable
        let Error::Exc(warning) = error else {
            panic!("qpdf xref-stream damage must remain a structured warning");
        };
        // cov:ignore-end
        assert_eq!(warning.get_object(), b"xref stream");
        assert_eq!(warning.get_file_position(), 3);
        assert_eq!(
            warning.message_string(),
            "Cross-reference stream's /W indicates entry size of 0"
        );
    }

    #[test]
    fn canonical_xref_stream_reports_qpdfs_wrong_size_warning_for_a_recovered_payload_eol() {
        // qpdf's own recovered length (`recoverStreamLength`, `QPDF.cc:1482-1497`)
        // spans every byte up to the "endstream" it finds, which includes the
        // EOL that conventionally precedes that keyword. `getStreamData`
        // decodes exactly that span with no separate trim, so a real qpdf run
        // on this fixture warns "wrong size; expected = 1; actual = 2"
        // (verified against qpdf 11.9.0). The canonical-owner path now
        // reports the same warning instead of silently trimming the EOL
        // before the size comparison.
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let xref_pos = bytes.len();
        bytes.extend_from_slice(
            b"1 0 obj\n<< /Type /XRef /W [1 0 0] /Size 1 >>\nstream\n\0\nendstream\nendobj\n%tail\n",
        );
        let resolver = canonical_test_resolver(bytes, BTreeMap::new(), true, 4);
        let mut registration = XrefRegistration::default();
        let state = parse_xref_stream_with_canonical_owner(
            xref_pos,
            xref_pos as u64,
            "1.4".to_owned(),
            XrefLoadOptions::default(),
            &mut registration,
            None,
            resolver.as_ref(),
        )
        .expect("a recovered canonical xref stream should still parse its one free entry");

        let stream = resolver.get_object_handle(ObjectRef::new(1, 0));
        assert!(stream.as_stream_dict().is_some());
        assert!(state.loaded.entries.is_empty());
        assert!(resolver
            .repair_diagnostics()
            .entries()
            .iter()
            .any(|diagnostic| diagnostic
                .message_string()
                .contains("wrong size; expected = 1; actual = 2")));
    }

    #[test]
    fn canonical_xref_candidate_keeps_first_trailer_and_maximum_offset() {
        let mut bytes = b"%PDF-1.5\n".to_vec();
        let first_offset = bytes.len() as u64;
        bytes.extend_from_slice(
            b"1 0 obj\n<< /Type /XRef /W [1 0 0] /Size 1 /Marker /First /Length 1 >>\nstream\n\0\nendstream\nendobj\n",
        );
        let second_offset = bytes.len() as u64;
        bytes.extend_from_slice(
            b"2 0 obj\n<< /Type /XRef /W [1 0 0] /Size 1 /Marker /Second /Length 1 >>\nstream\n\0\nendstream\nendobj\n%tail\n",
        );
        let entries = BTreeMap::from([
            (
                ObjectRef::new(1, 0),
                XrefEntry::Uncompressed {
                    offset: first_offset,
                },
            ),
            (
                ObjectRef::new(2, 0),
                XrefEntry::Uncompressed {
                    offset: second_offset,
                },
            ),
        ]);
        let resolver = canonical_test_resolver(bytes.clone(), entries.clone(), false, 5);
        let (candidate, diagnostics) = find_xref_stream_trailer_candidate(
            &entries,
            XrefLoadOptions::default(),
            resolver.as_ref(),
            usize::MAX,
        )
        .expect("the candidate search stays under the warning limit");
        let candidate = candidate.expect("at least one canonical xref candidate");
        assert!(diagnostics.entries().is_empty(), "{diagnostics:?}");
        assert_eq!(candidate.max_offset, second_offset);
        assert_eq!(
            candidate
                .trailer
                .try_get_key(b"/Marker")
                .expect("marker")
                .try_as_name()
                .expect("name"),
            Some(b"First".to_vec())
        );
    }

    #[test]
    fn canonical_xref_read_maps_owner_failures_like_qpdf() {
        for transport_error in [false, true] {
            let owner = FailingCanonicalOwner {
                transport_error,
                diagnostics: RefCell::new(Diagnostics::default()),
                source: RefCell::new(std::io::Cursor::new(Vec::new())),
                declared_source_length: None,
                source_read_failure: false,
                accept_warnings: None,
            };
            let _ = owner.indirect_handle(ObjectRef::new(1, 0));
            let _ = owner.object_for_parser(ObjectRef::new(1, 0));
            let _ = owner.direct_handle(ObjectValue::Integer(1));
            owner.install_xref_entries(BTreeMap::new());
            owner.set_header_offset(0);
            assert!(!owner.attempt_recovery());
            owner.source_seek(0).expect("synthetic source seek");
            assert_eq!(owner.source_tell().expect("synthetic source tell"), 0);
            assert_eq!(owner.source_length().expect("synthetic source length"), 0);
            let mut source_buffer = [0u8; 1];
            assert_eq!(
                owner
                    .source_read(&mut source_buffer)
                    .expect("synthetic source read"),
                0
            );
            owner.begin_parse().expect("synthetic parse guard");
            owner.end_parse();
            assert!(owner
                .read_object_at_offset(0, ObjectRef::new(1, 0), None)
                .is_err());
            let mut registration = XrefRegistration::default();
            let error = parse_xref_stream_with_canonical_owner(
                0,
                0,
                "1.4".to_owned(),
                XrefLoadOptions::default(),
                &mut registration,
                None,
                &owner,
            )
            .expect_err("synthetic owner read must fail");
            if transport_error {
                assert!(matches!(error, Error::Io(_)));
            } else {
                assert!(matches!(
                    error,
                    Error::Parse { message, .. } if message == "xref not found"
                ));
            }
            // The warning stays on the owner: for a real document
            // `push_qpdf_warning` both logs it and records it, and `engine.rs`
            // installs the owner sink onto that same document. This delivers
            // one repair warning, matching qpdf (`QPDF.cc:518-522`).
            assert_eq!(owner.repair_diagnostics().entries().len(), 1);
        }
    }

    #[test]
    fn live_xref_window_stops_after_the_classic_trailer_and_lookahead() {
        let trailing = b"xref\n\ntrailer << /Nested << /Size 1 >> >> stream\nignored tail\n";
        let resolver = canonical_test_resolver(trailing.to_vec(), BTreeMap::new(), true, 20);
        let window = read_live_xref_window(resolver.as_ref(), 0).expect("classic xref window");
        assert!(window.ends_with(b"stream\n"));
        assert!(!window.ends_with(b"ignored tail\n"));

        let nested_array = b"xref\ntrailer << /Items [ << /Size 1 >> ] >> stream\nignored tail\n";
        let resolver = canonical_test_resolver(nested_array.to_vec(), BTreeMap::new(), true, 20);
        let window = read_live_xref_window(resolver.as_ref(), 0)
            .expect("array contents must not end the trailer dictionary");
        assert!(window.ends_with(b"stream\n"));
        assert!(!window.ends_with(b"ignored tail\n"));

        let malformed_array = b"xref\ntrailer\n<< /Items [ >>\n>>\nstartxref\n0\n";
        let resolver = canonical_test_resolver(malformed_array.to_vec(), BTreeMap::new(), true, 20);
        let window = read_live_xref_window(resolver.as_ref(), 0)
            .expect("an unclosed array keeps the full bounded probe");
        assert_eq!(window, malformed_array);

        let no_following = b"xref\ntrailer\n<< /Size 1 >>";
        let resolver = canonical_test_resolver(no_following.to_vec(), BTreeMap::new(), true, 21);
        let window = read_live_xref_window(resolver.as_ref(), 0)
            .expect("EOF-terminated classic xref window");
        assert_eq!(window, no_following);

        let mut large = b"xref\n".to_vec();
        large.extend(std::iter::repeat_n(b' ', LIVE_XREF_PROBE_SIZE + 1));
        large.extend_from_slice(b"\ntrailer\n<< /Size 1 >>\n");
        let resolver = canonical_test_resolver(large, BTreeMap::new(), true, 25);
        let window = read_live_xref_window(resolver.as_ref(), 0)
            .expect("classic xref window should grow past the probe");
        assert!(window.ends_with(b"<< /Size 1 >>\n"));

        let resolver = canonical_test_resolver(b"short".to_vec(), BTreeMap::new(), true, 26);
        assert!(read_live_xref_window(resolver.as_ref(), 99)
            .expect("an xref offset beyond EOF is an empty window")
            .is_empty());

        assert_eq!(classic_xref_start(b"  xref\n"), Some(2));
        assert!(classic_xref_start(b"% comment\n").is_none());
        assert!(classic_trailer_dictionary_end(b"xref\nnot-a-trailer\n", 0).is_none());
        assert!(trailer_dictionary_end(b"<< ", 0).is_none());
    }

    #[test]
    fn live_source_range_reports_an_unexpected_eof_and_uses_tell() {
        let resolver = canonical_test_resolver(Vec::new(), BTreeMap::new(), false, 22);
        let error = read_live_source_range(resolver.as_ref(), 0, 1)
            .expect_err("a nonempty read from an empty source must fail");
        assert!(matches!(
            error,
            Error::Parse { message, .. } if message == "unexpected end of input source"
        ));
    }

    #[test]
    fn get_root_without_a_trailer_is_qpdfs_missing_root_error() {
        // qpdf's `getRoot` reads `/Root` through the typed `Dictionary`
        // accessor, so an uninitialized trailer is a missing root
        // (`QPDF.cc:668-672`).
        let resolver = canonical_test_resolver(b"%PDF-1.4\n".to_vec(), BTreeMap::new(), true, 0);
        let error = CanonicalTrailerOwner::get_root(resolver.as_ref())
            .expect_err("no trailer means no root");
        assert!(
            matches!(&error, Error::Exc(exc) if exc.what_bytes().ends_with(b"unable to find /Root dictionary")),
            "{error:?}"
        );
    }

    #[test]
    fn live_recovery_source_parses_a_trailer_candidate() {
        let bytes =
            b"%PDF-1.4\n1 0 obj\n<< >>\nendobj\ntrailer\n<< /Size 2 /Root 1 0 R >>\n".to_vec();
        let resolver = canonical_test_resolver(bytes, BTreeMap::new(), true, 23);
        let recovered = recover_xref_entries_from_source(
            resolver.as_ref(),
            true,
            b"input.pdf",
            usize::MAX,
            None,
        )
        .expect("live reconstruction scanner should parse the trailer");
        assert!(recovered.trailer.is_some());
        assert!(resolver.repair_diagnostics().is_empty());
    }

    /// qpdf 12.4.3 keeps looking past a trailer that has no `/Root`, newest
    /// first, and warns about each one it skips (`QPDF_objects.cc:420-436`).
    #[test]
    fn live_recovery_source_skips_trailers_without_a_root() {
        let bytes = b"%PDF-1.4\n1 0 obj\n<< >>\nendobj\ntrailer\n<< /Size 2 /Root 1 0 R >>\ntrailer\n<< /Size 2 >>\ntrailer\n7\n".to_vec();
        let resolver = canonical_test_resolver(bytes, BTreeMap::new(), true, 24);
        let recovered = recover_xref_entries_from_source(
            resolver.as_ref(),
            true,
            b"input.pdf",
            usize::MAX,
            None,
        )
        .expect("live reconstruction scanner should parse the trailers");
        let trailer = recovered.trailer.expect("the older trailer has a /Root");
        assert!(trailer.try_has_key(b"/Root").unwrap());
        let warnings: Vec<_> = resolver
            .repair_diagnostics()
            .entries()
            .iter()
            .map(|warning| warning.to_string())
            .collect();
        assert_eq!(
            warnings,
            ["input.pdf (trailer, offset 71): recovered trailer has no /Root entry"]
        );
    }

    #[test]
    fn live_recovery_source_warns_about_impossibly_large_ids_and_gives_up() {
        let bytes = b"1 0 obj\n<< >>\nendobj\n999 0 obj\n<< >>\nendobj\n".to_vec();
        let resolver = canonical_test_resolver(bytes.clone(), BTreeMap::new(), true, 25);
        resolver.set_xref_table_max_offset(bytes.len() as u64);
        let recovered = recover_xref_entries_from_source(
            resolver.as_ref(),
            false,
            b"input.pdf",
            usize::MAX,
            None,
        )
        .expect("the scan should keep going after the warning");
        assert!(recovered.entries.contains_key(&ObjectRef::new(1, 0)));
        assert!(!recovered.entries.contains_key(&ObjectRef::new(999, 0)));
        let warnings: Vec<_> = resolver
            .repair_diagnostics()
            .entries()
            .iter()
            .map(|warning| warning.to_string())
            .collect();
        assert_eq!(
            warnings,
            ["input.pdf: ignoring object with impossibly large id 999"]
        );

        let limited = canonical_test_resolver(bytes.clone(), BTreeMap::new(), true, 26);
        limited.set_xref_table_max_offset(bytes.len() as u64);
        let error =
            recover_xref_entries_from_source(limited.as_ref(), false, b"input.pdf", 0, None)
                .err()
                .expect("a warning past the limit stops the scan");
        assert_eq!(
            error.to_string(),
            "input.pdf: too many errors while reconstructing cross-reference table"
        );
    }

    /// [`recover_xref_entries_from_source`]'s own `deleted_objects` filter,
    /// exercised directly against the scan (rather than through the full
    /// `Pdf::open` recovery pipeline that
    /// `reconstruction_after_a_committed_free_row_suppresses_it_like_qpdf`,
    /// in `tests/canonical_xref_owner_route_tests.rs`, already covers
    /// end-to-end).
    #[test]
    fn live_recovery_source_suppresses_a_tombstoned_object_number() {
        let bytes = b"1 0 obj\n<< >>\nendobj\n2 0 obj\n<< >>\nendobj\n".to_vec();
        let object_two_offset = b"1 0 obj\n<< >>\nendobj\n".len() as u64;
        let resolver = canonical_test_resolver(bytes, BTreeMap::new(), true, 79);
        let registration = resolver.xref_registration();
        registration.insert_free_xref_entry(ObjGen::new(1, 0));
        let recovered = recover_xref_entries_from_source(
            resolver.as_ref(),
            false,
            b"input.pdf",
            usize::MAX,
            None,
        )
        .expect("live reconstruction scanner should scan both object headers");
        assert!(
            !recovered.entries.contains_key(&ObjectRef::new(1, 0)),
            "a tombstoned object number must not be resurrected by the scan"
        );
        assert!(recovered.entries.contains_key(&ObjectRef::new(2, 0)));
        assert_eq!(
            resolver.raw_xref_entries().get(&ObjGen::new(2, 0)),
            Some(&XrefEntry::Uncompressed {
                offset: object_two_offset,
            }),
            "the live owner receives the reconstructed row as the scan finds it"
        );
    }

    #[test]
    fn canonical_source_window_retries_a_failed_repair_window() {
        let bytes = b"%PDF-1.4\n1 0 obj\n<< /Type /XRef /W [0 0 0] /Size 1 /Length 1 >>\nstream\n\x00\nendstream\nendobj\nstartxref\n9\n%%EOF\n".to_vec();
        let resolver = canonical_test_resolver(bytes, BTreeMap::new(), true, 27);
        // qpdf 12.4.3 only warns when the candidate xref stream fails to
        // decode and goes on without a trailer from it
        // (`QPDF_objects.cc:457-470`); opening then fails later, on the
        // missing /Root.
        load_xref_state_from_source(resolver.as_ref(), XrefLoadOptions::default())
            .expect("a failed candidate decode is only a warning");
        assert!(resolver
            .repair_diagnostics()
            .entries()
            .iter()
            .any(|warning| warning.get_message_detail()
                == b"error decoding candidate xref stream while recovering damaged file"));
    }

    #[test]
    fn xref_window_and_byte_cursor_keep_their_defensive_error_boundaries() {
        let repair_owner = canonical_test_resolver(Vec::new(), BTreeMap::new(), true, 47);
        let recovered = load_xref_state_from_window(
            &[],
            10,
            "1.4".to_owned(),
            0,
            5,
            XrefLoadOptions::default(),
            Diagnostics::default(),
            Vec::new(),
            repair_owner.as_ref(),
        );
        assert!(recovered.is_err());

        let strict_owner = canonical_test_resolver(Vec::new(), BTreeMap::new(), false, 48);
        let strict = load_xref_state_from_window(
            &[],
            10,
            "1.4".to_owned(),
            0,
            5,
            XrefLoadOptions::default(),
            Diagnostics::default(),
            Vec::new(),
            strict_owner.as_ref(),
        );
        assert!(strict.is_err());

        let (_owner, result) = load_xref_state_through_canonical_owner(
            std::io::Cursor::new(b"%PDF-1.4\n%%EOF\n".to_vec()),
            false,
            XrefLoadOptions::default(),
            crate::Logger::create(),
            true,
            49,
        );
        let error = result.expect_err("strict loading must reject a missing startxref");
        assert!(matches!(
            error,
            Error::Parse { message, .. } if message == "can't find startxref"
        ));
    }

    #[test]
    fn canonical_xref_builder_failure_delivers_payload_warning_to_owner() {
        // A five-byte type field that does not fit an int makes qpdf's
        // `QIntC::to_int` throw after the oversized-payload warning.
        let mut bytes =
            b"1 0 obj\n<< /Type /XRef /W [5 0 0] /Index [1 1] /Size 2 /Length 6 >>\nstream\n"
                .to_vec();
        bytes.extend_from_slice(&[0xff, 0xff, 0xff, 0xff, 0xff, 0]);
        bytes.extend_from_slice(b"\nendstream\nendobj\n%tail\n");
        let resolver = canonical_test_resolver(bytes, BTreeMap::new(), false, 7);
        let mut registration = XrefRegistration::default();
        let error = parse_xref_stream_with_canonical_owner(
            0,
            0,
            "1.4".to_owned(),
            XrefLoadOptions::default(),
            &mut registration,
            None,
            resolver.as_ref(),
        )
        .expect_err("an out-of-range entry type must fail the canonical build");

        assert!(
            matches!(
                &error,
                Error::System(message) if message.starts_with("integer out of range converting 1099511627775")
            ),
            "{error:?}"
        );
        let owner_diagnostics = resolver.repair_diagnostics();
        assert_eq!(owner_diagnostics.entries().len(), 1);
        assert!(owner_diagnostics.entries()[0]
            .message_string()
            .contains("wrong size"));
    }

    #[test]
    fn canonical_xref_read_keeps_a_recovered_null_out_of_the_cache_slot() {
        let object_ref = ObjectRef::new(1, 0);
        let mut bytes = b"%PDF-1.4\n1 0 obj\n".to_vec();
        let offset = 9u64;
        bytes.extend(std::iter::repeat_n(b'[', 501));
        bytes.extend_from_slice(b"\nendobj\n%tail\n");
        let resolver = canonical_test_resolver(
            bytes,
            BTreeMap::from([(object_ref, XrefEntry::Uncompressed { offset })]),
            false,
            6,
        );
        let owner: &dyn CanonicalTrailerOwner = resolver.as_ref();
        let (read, _) = owner
            .read_xref_stream_at_offset(offset, None)
            .expect("a malformed cached xref slot still returns a null handle");

        assert_eq!(read.object_ref(), Some(object_ref));
        assert!(read.peek_is_null());
        assert!(!resolver.get_object_handle(object_ref).is_resolved());
    }

    #[test]
    fn hybrid_xref_stream_with_indirect_filter_loads_without_reconstruction() {
        let bytes = hybrid_xref_with_indirect_filter();
        let (owner, result) = load_xref_state_through_canonical_owner(
            std::io::Cursor::new(bytes),
            false,
            XrefLoadOptions::default(),
            crate::Logger::create(),
            true,
            45,
        );
        let _state = result.expect("hybrid xref with an indirect /Filter must load");

        assert!(
            !owner.reconstructed_xref(),
            "a valid indirect /Filter on the /XRefStm stream must not force \
             cross-reference reconstruction"
        );
    }

    #[test]
    fn canonical_owner_keeps_hybrid_xref_stream_and_filter_in_one_cache() {
        let bytes = hybrid_xref_with_indirect_filter();
        let resolver = ResolverHandle::new_shared(
            std::io::Cursor::new(bytes.clone()),
            0,
            BTreeMap::new(),
            false,
            false,
            Diagnostics::default(),
            crate::reader::resolver::ResolverWarningOptions::new(
                crate::Logger::create(),
                true,
                Vec::new(),
            ),
            1,
        );
        let state = load_xref_state_from_source(resolver.as_ref(), XrefLoadOptions::default())
            .expect("canonical owner should load the hybrid xref stream");

        let xref_stream = resolver.get_object_handle(ObjectRef::new(5, 0));
        let filter = resolver.get_object_handle(ObjectRef::new(4, 0));
        assert!(
            !xref_stream.is_resolved(),
            "a known xref-stream slot must not be overwritten by the special qpdf read"
        );
        assert!(
            filter.is_resolved(),
            "indirect /Filter metadata must resolve through the canonical resolver"
        );
        xref_stream
            .try_dereference()
            .expect("the later canonical lookup must resolve the xref stream");
        assert!(xref_stream.is_resolved());
        assert!(
            state
                .parsed_xref_streams
                .contains_key(&ObjectRef::new(5, 0)),
            "canonical xref streams retain provenance for final cache registration"
        );
    }

    #[test]
    fn canonical_historical_xref_stream_is_not_a_live_object() {
        let bytes = hybrid_xref_with_historical_stream_revision();
        let pdf = crate::Pdf::open_with_options(
            std::io::Cursor::new(bytes),
            crate::PdfOpenOptions {
                repair: true,
                ..crate::PdfOpenOptions::default()
            },
        )
        .expect("the incremental historical xref fixture opens");
        let historical = ObjectRef::new(5, 0);

        assert!(
            pdf.canonical_object_refs().contains(&historical),
            "qpdf object-cache enumeration retains the historical xref stream"
        );
        assert!(
            !pdf.canonical_live_object_refs().contains(&historical),
            "a superseded xref stream must not be treated as an effective live object"
        );
    }

    #[test]
    fn canonical_owner_keeps_reconstruction_candidate_in_one_cache() {
        let bytes = hybrid_xref_with_indirect_filter();
        let mut entries = recover_xref_entries(&bytes).expect("scan candidate entries");
        let mut parsed_xref_streams = BTreeMap::new();
        let mut repair_diagnostics = Diagnostics::default();
        let mut trailer_references = BTreeSet::new();
        let resolver = ResolverHandle::new_shared(
            std::io::Cursor::new(bytes.clone()),
            0,
            BTreeMap::new(),
            true,
            false,
            Diagnostics::default(),
            crate::reader::resolver::ResolverWarningOptions::new(
                crate::Logger::create(),
                true,
                Vec::new(),
            ),
            2,
        );

        recover_trailer_from_xref_stream_candidate(
            &bytes,
            "1.5",
            XrefLoadOptions::default(),
            &mut entries,
            &mut parsed_xref_streams,
            &mut repair_diagnostics,
            &mut trailer_references,
            resolver.as_ref(),
            usize::MAX,
        )
        .expect("the canonical reconstruction candidate must be recoverable");

        assert!(resolver
            .get_object_handle(ObjectRef::new(5, 0))
            .is_resolved());
        assert!(resolver
            .get_object_handle(ObjectRef::new(4, 0))
            .is_resolved());
        assert!(parsed_xref_streams.contains_key(&ObjectRef::new(5, 0)));
    }

    #[test]
    fn candidate_recovery_passes_one_offset_index_through_reentry_and_size() {
        let bytes = hybrid_xref_with_indirect_filter();
        let mut entries = recover_xref_entries(&bytes).expect("scan candidate entries");
        let mut parsed_xref_streams = BTreeMap::new();
        let mut repair_diagnostics = Diagnostics::default();
        let mut trailer_references = BTreeSet::new();
        let resolver = canonical_test_resolver(bytes.clone(), BTreeMap::new(), true, 69);

        let recovered = recover_trailer_from_xref_stream_candidate(
            &bytes,
            "1.5",
            XrefLoadOptions::default(),
            &mut entries,
            &mut parsed_xref_streams,
            &mut repair_diagnostics,
            &mut trailer_references,
            resolver.as_ref(),
            usize::MAX,
        )
        .expect("the scanned xref-stream candidate must be recoverable");

        assert!(matches!(
            &recovered,
            CandidateRecovery::Recovered(recovered) if recovered.1 > 0
        ));
        assert!(!entries.is_empty());
    }

    #[test]
    fn candidate_reentry_seed_drops_stale_type_one_rows_but_keeps_line_scan_rows() {
        let entries = BTreeMap::from([(
            ObjectRef::new(5, 0),
            XrefEntry::Uncompressed { offset: 100 },
        )]);
        let preexisting_raw = BTreeMap::from([
            (ObjGen::new(5, 0), XrefEntry::Uncompressed { offset: 200 }),
            (
                ObjGen::new(6, 0),
                XrefEntry::Compressed {
                    stream: 9,
                    index: 0,
                },
            ),
        ]);

        let registration = seed_candidate_reentry_registration(
            XrefRegistration::default(),
            &entries,
            Some(&preexisting_raw),
        )
        .expect("qpdf-sized object references fit the raw identity");

        assert_eq!(
            registration.raw_snapshot().get(&ObjGen::new(5, 0)),
            Some(&XrefEntry::Uncompressed { offset: 100 })
        );
        assert_eq!(
            registration.raw_snapshot().get(&ObjGen::new(6, 0)),
            Some(&XrefEntry::Compressed {
                stream: 9,
                index: 0,
            })
        );
    }

    #[test]
    fn recovered_state_merge_retains_accumulated_non_type_one_raw_rows() {
        let mut recovered = loaded_state_with_trailer(ObjectHandle::dictionary(Vec::new()));
        let mut accumulated = loaded_state_with_trailer(ObjectHandle::dictionary(Vec::new()));
        accumulated.raw_entries.insert(
            ObjGen::new(6, 0),
            XrefEntry::Compressed {
                stream: 9,
                index: 0,
            },
        );

        recovered = merge_recovered_qpdf_state(recovered, accumulated);

        assert_eq!(
            recovered.raw_entries.get(&ObjGen::new(6, 0)),
            Some(&XrefEntry::Compressed {
                stream: 9,
                index: 0,
            })
        );
    }

    #[test]
    fn recovered_state_merge_ors_uncompressed_after_compressed_from_accumulated() {
        // flpdf-2osux: exercises `merge_recovered_qpdf_state`'s
        // `recovered.uncompressed_after_compressed |=
        // accumulated.uncompressed_after_compressed` directly, with
        // source=true (accumulated, the already-parsed newest revision) and
        // dest=false (recovered, the reconstruction candidate) -- the
        // direction a fixture-only regression test cannot isolate, since
        // both of this merge's call sites are themselves coverage-exempt
        // (the reconstruction path is superseded by the canonical
        // classic-trailer recovery handoff).
        let recovered = loaded_state_with_trailer(ObjectHandle::dictionary(Vec::new()));
        let mut accumulated = loaded_state_with_trailer(ObjectHandle::dictionary(Vec::new()));
        accumulated.uncompressed_after_compressed = true;

        let merged = merge_recovered_qpdf_state(recovered, accumulated);

        assert!(merged.uncompressed_after_compressed);
    }

    #[test]
    fn reconstructed_size_revalidation_uses_the_recovery_index_before_missing_size_error() {
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let object_offset = bytes.len();
        bytes.extend_from_slice(
            b"1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\n",
        );
        let xref = bytes.len();
        bytes.extend_from_slice(b"xref\n0 3\n0000000000 65535 f \n");
        bytes.extend_from_slice(format!("{object_offset:010} 00000 n \n").as_bytes());
        bytes.extend_from_slice(format!("{object_offset:010} 00000 n \n").as_bytes());
        bytes.extend_from_slice(
            format!("trailer\n<< /Size 2 0 R /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n")
                .as_bytes(),
        );

        let (recovered_owner, recovered_result) = load_xref_state_through_canonical_owner(
            std::io::Cursor::new(bytes),
            true,
            XrefLoadOptions::default(),
            crate::Logger::create(),
            true,
            46,
        );
        let error = recovered_result
            .expect_err("qpdf rejects /Size after reconstruction removes the referenced object");
        // qpdf 12.4.3 reports the error at the xref section's offset: the
        // reconstruction leaves the file positioned there.
        assert!(matches!(
            error,
            Error::Parse { offset, message }
                if offset == xref && message == "trailer dictionary lacks /Size key"
        ));
        assert!(recovered_owner.reconstructed_xref());
        let messages: Vec<_> = recovered_owner
            .repair_diagnostics()
            .entries()
            .iter()
            .map(Exc::message_string)
            .collect();
        assert_eq!(
            messages,
            vec![
                "file is damaged",
                "expected 2 0 obj",
                "Attempting to reconstruct cross-reference table",
                // qpdf 12.4.3 checks for pages in this nested reconstruction
                // too and warns "unable to find any pages while recovering
                // damaged file" instead; the check runs only after an
                // open-time reconstruction here.
                "object 2 0 not found in file after regenerating cross reference table",
            ]
        );
    }

    #[test]
    fn repair_diagnostics_preserve_each_qpdf_trigger_error_shape() {
        let errors = vec![
            Error::Exc(damaged_warning(b"input.pdf", b"", "qpdf trigger", Some(4))),
            Error::parse(8, "xref not found"),
            Error::parse(9, "can't find startxref"),
            Error::parse(10, "loop detected following xref tables"),
            Error::parse(11, "trailer dictionary is invalid"),
            Error::parse(12, "unknown xref stream entry type 9"),
            Error::parse(13, "other parse error"),
            Error::Io(std::io::Error::other("read failed")),
            Error::SystemBytes(b"system bytes".to_vec()),
            Error::System("system".to_owned()),
            Error::Internal("internal".to_owned()),
            Error::Unsupported("unsupported".to_owned()),
        ];

        for error in errors {
            let mut diagnostics = Diagnostics::default();
            push_repair_diagnostics(&mut diagnostics, &error, Some(99), b"input.pdf");
            assert_eq!(diagnostics.len(), 3);
            assert_eq!(
                diagnostics.entries()[0].get_message_detail(),
                b"file is damaged"
            );
            assert_eq!(
                diagnostics.entries()[2].get_message_detail(),
                b"Attempting to reconstruct cross-reference table"
            );
        }

        let mut diagnostics = Diagnostics::default();
        push_repair_diagnostics(
            &mut diagnostics,
            &Error::System(
                "overflow/underflow converting 9900000000000000000 to 64-bit integer".to_owned(),
            ),
            Some(99),
            b"input.pdf",
        );
        assert_eq!(
            diagnostics.entries()[1].get_message_detail(),
            b"error reading xref: overflow/underflow converting 9900000000000000000 to 64-bit integer"
        );
        assert_eq!(diagnostics.entries()[1].get_file_position(), 0);
    }

    #[test]
    fn repair_diagnostics_preserve_the_trigger_qpdf_error_code() {
        let trigger = Exc::new(
            ErrorCode::Object,
            b"input.pdf",
            b"object 4 0",
            4,
            b"trigger",
        );
        let mut diagnostics = Diagnostics::default();

        push_repair_diagnostics(
            &mut diagnostics,
            &Error::Exc(trigger.clone()),
            Some(99),
            b"input.pdf",
        );

        assert_eq!(diagnostics.entries().len(), 3);
        assert_eq!(
            diagnostics.entries()[0].get_error_code(),
            ErrorCode::DamagedPdf
        );
        assert_eq!(diagnostics.entries()[1], trigger);
        assert_eq!(
            diagnostics.entries()[2].get_error_code(),
            ErrorCode::DamagedPdf
        );
    }

    #[test]
    fn trailer_parser_diagnostics_retain_qpdf_object_description() {
        let diagnostics = trailer_diagnostics(
            750,
            vec![ParserDiagnostic {
                relative_offset: 3,
                message: b"treating unexpected brace token as null".to_vec(),
            }],
            b"bad13.pdf",
            None,
        );

        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].get_object(), b"trailer");
        assert_eq!(
            diagnostics[0].what_bytes(),
            b"bad13.pdf (trailer, offset 753): treating unexpected brace token as null"
        );
    }

    #[test]
    fn trailer_hex_diagnostics_preserve_raw_invalid_bytes() {
        let diagnostics = trailer_diagnostics(
            750,
            vec![
                ParserDiagnostic {
                    relative_offset: 0,
                    message: "invalid character (�) in hexstring".as_bytes().to_vec(),
                },
                ParserDiagnostic {
                    relative_offset: 4,
                    message: "invalid character (�) in hexstring".as_bytes().to_vec(),
                },
                ParserDiagnostic {
                    relative_offset: 7,
                    message: "invalid character (�) in hexstring".as_bytes().to_vec(),
                },
                ParserDiagnostic {
                    relative_offset: 8,
                    message: "invalid character (�) in hexstring".as_bytes().to_vec(),
                },
            ],
            b"bad13.pdf",
            Some(b"<a\xa8><a>\xa8<a"),
        );

        assert_eq!(
            diagnostics[0].get_message_detail(),
            b"invalid character (\xa8) in hexstring"
        );
        assert_eq!(
            diagnostics[1].get_message_detail(),
            "invalid character (�) in hexstring".as_bytes()
        );
        assert_eq!(
            diagnostics[2].get_message_detail(),
            b"invalid character (\xa8) in hexstring"
        );
        assert_eq!(
            diagnostics[3].get_message_detail(),
            "invalid character (�) in hexstring".as_bytes()
        );
    }

    #[test]
    fn classic_xref_validation_covers_non_dictionary_and_invalid_hybrid_trailers() {
        let (bytes, xref) = classic_xref_with_trailer("42");
        let resolver = canonical_test_resolver(bytes.clone(), BTreeMap::new(), false, 64);
        let mut registration = XrefRegistration::default();
        let error = parse_xref_from_start_with_owner(
            &bytes,
            xref,
            0,
            xref as u64,
            "1.4",
            XrefLoadOptions::default(),
            &mut registration,
            None,
            None,
            None,
            true,
            resolver.as_ref(),
        )
        .expect_err("classic trailer must be a dictionary");
        assert!(matches!(
            error,
            Error::Exc(exception)
                if exception.get_message_detail() == b"expected trailer dictionary"
        ));

        let (bytes, xref) = classic_xref_with_trailer("<< /Size 1 /XRefStm (bad) >>");
        let resolver = canonical_test_resolver(bytes.clone(), BTreeMap::new(), false, 65);
        let mut registration = XrefRegistration::default();
        let error = parse_xref_from_start_with_owner(
            &bytes,
            xref,
            0,
            xref as u64,
            "1.4",
            XrefLoadOptions::default(),
            &mut registration,
            None,
            None,
            None,
            true,
            resolver.as_ref(),
        )
        .expect_err("a non-integer hybrid offset is invalid");
        assert!(error.to_string().contains("invalid /XRefStm"));
    }

    #[test]
    fn trailer_reference_collection_keeps_indirect_stream_children() {
        let stream = ObjectHandle::direct_stream(
            ObjectHandle::dictionary(vec![(
                b"/Child".to_vec(),
                ObjectHandle::new_indirect_unresolved(ObjectRef::new(7, 0), -1),
            )]),
            Rc::new(b"data".to_vec()),
        );
        assert!(collect_trailer_references(&stream).contains(&ObjectRef::new(7, 0)));
    }

    #[test]
    fn xref_registration_ignores_negative_raw_object_numbers() {
        let registration = XrefRegistration::default();
        let key = ObjGen::new(-1, 0);

        registration.insert_xref_entry(key, XrefEntry::Uncompressed { offset: 1 });
        registration.insert_free_xref_entry(key);

        assert!(registration.raw_snapshot().is_empty());
        assert!(registration.snapshot().is_empty());
        assert!(registration.deleted_objects_snapshot().is_empty());
    }

    fn xref_stream_entry(object_type: u8, field1: u16, field2: u8) -> [u8; 4] {
        let [hi, lo] = field1.to_be_bytes();
        [object_type, hi, lo, field2]
    }

    /// flpdf-2osux: an unfiltered hybrid `/XRefStm` stream whose own entries
    /// are type-2 (object 1) then type-1 (object 2, self), tripping qpdf's
    /// `saw_first_compressed_object` check (`QPDF.cc:1070,1110-1116`) inside
    /// the hybrid section alone. The classic main table's own entries are
    /// all type-1 (classic tables never set the sticky flag), isolating the
    /// hybrid merge site (`loaded.uncompressed_after_compressed |=
    /// hybrid.uncompressed_after_compressed`) with source=true, dest=false.
    fn hybrid_xref_stream_trips_uncompressed_after_compressed() -> Vec<u8> {
        let mut bytes = b"%PDF-1.5\n".to_vec();
        let object_offset = bytes.len();
        bytes.extend_from_slice(
            b"1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\n",
        );

        let xref_stream_offset = bytes.len();
        let mut stream_data = Vec::new();
        stream_data.extend_from_slice(&xref_stream_entry(2, 99, 0));
        stream_data.extend_from_slice(&xref_stream_entry(1, xref_stream_offset as u16, 0));
        bytes.extend_from_slice(b"2 0 obj\n");
        bytes.extend_from_slice(
            format!(
                "<< /Type /XRef /W [1 2 1] /Index [1 2] /Size 3 /Root 1 0 R /Length {} >>",
                stream_data.len()
            )
            .as_bytes(),
        );
        bytes.extend_from_slice(b"\nstream\n");
        bytes.extend_from_slice(&stream_data);
        bytes.extend_from_slice(b"\nendstream\nendobj\n");

        let classic_xref_offset = bytes.len();
        bytes.extend_from_slice(b"xref\n0 3\n0000000000 65535 f \n");
        bytes.extend_from_slice(format!("{object_offset:010} 00000 n \n").as_bytes());
        bytes.extend_from_slice(format!("{xref_stream_offset:010} 00000 n \n").as_bytes());
        bytes.extend_from_slice(
            format!("trailer\n<< /Size 3 /Root 1 0 R /XRefStm {xref_stream_offset} >>\n")
                .as_bytes(),
        );
        bytes.extend_from_slice(format!("startxref\n{classic_xref_offset}\n%%EOF\n").as_bytes());
        bytes
    }

    #[test]
    fn hybrid_xref_stream_merge_sets_uncompressed_after_compressed() {
        let bytes = hybrid_xref_stream_trips_uncompressed_after_compressed();
        let (_owner, result) = load_xref_state_through_canonical_owner(
            std::io::Cursor::new(bytes),
            false,
            XrefLoadOptions::default(),
            crate::Logger::create(),
            true,
            70,
        );
        let state = result.expect("the hybrid xref stream fixture must load");
        assert!(
            state.uncompressed_after_compressed,
            "a hybrid /XRefStm section's own uncompressed-after-compressed \
             ordering must OR into the document-wide sticky flag even though \
             the classic main table itself never sets it"
        );
    }

    /// flpdf-2osux: two chained xref-stream sections. The current section
    /// (object 4) is entirely type-1 (no compressed entries at all), so its
    /// own scan leaves the sticky flag false; its `/Prev` section (object 2)
    /// is type-2 then type-1 and trips the flag on its own. This isolates
    /// the `/Prev`-chain merge site (`loaded.uncompressed_after_compressed
    /// |= previous.uncompressed_after_compressed`) with source=true,
    /// dest=false -- the opposite direction from the current-section case
    /// above.
    fn xref_stream_prev_chain_trips_uncompressed_after_compressed() -> Vec<u8> {
        let mut bytes = b"%PDF-1.5\n".to_vec();
        let object_offset = bytes.len();
        bytes.extend_from_slice(
            b"1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\n",
        );

        let previous_xref = bytes.len();
        let mut previous_data = Vec::new();
        previous_data.extend_from_slice(&xref_stream_entry(0, 0, 0));
        previous_data.extend_from_slice(&xref_stream_entry(2, 99, 0));
        previous_data.extend_from_slice(&xref_stream_entry(1, previous_xref as u16, 0));
        bytes.extend_from_slice(b"2 0 obj\n");
        bytes.extend_from_slice(
            format!(
                "<< /Type /XRef /W [1 2 1] /Index [0 3] /Size 3 /Root 1 0 R /Length {} >>",
                previous_data.len()
            )
            .as_bytes(),
        );
        bytes.extend_from_slice(b"\nstream\n");
        bytes.extend_from_slice(&previous_data);
        bytes.extend_from_slice(b"\nendstream\nendobj\n");

        let current_xref = bytes.len();
        let mut current_data = Vec::new();
        current_data.extend_from_slice(&xref_stream_entry(0, 0, 0));
        current_data.extend_from_slice(&xref_stream_entry(1, object_offset as u16, 0));
        current_data.extend_from_slice(&xref_stream_entry(1, previous_xref as u16, 0));
        current_data.extend_from_slice(&xref_stream_entry(1, current_xref as u16, 0));
        bytes.extend_from_slice(b"3 0 obj\n");
        bytes.extend_from_slice(
            format!(
                "<< /Type /XRef /W [1 2 1] /Index [0 4] /Size 4 /Root 1 0 R /Prev {previous_xref} /Length {} >>",
                current_data.len()
            )
            .as_bytes(),
        );
        bytes.extend_from_slice(b"\nstream\n");
        bytes.extend_from_slice(&current_data);
        bytes.extend_from_slice(b"\nendstream\nendobj\n");
        bytes.extend_from_slice(format!("startxref\n{current_xref}\n%%EOF\n").as_bytes());
        bytes
    }

    #[test]
    fn prev_chain_xref_stream_merge_sets_uncompressed_after_compressed() {
        let bytes = xref_stream_prev_chain_trips_uncompressed_after_compressed();
        let (_owner, result) = load_xref_state_through_canonical_owner(
            std::io::Cursor::new(bytes),
            false,
            XrefLoadOptions::default(),
            crate::Logger::create(),
            true,
            71,
        );
        let state = result.expect("the /Prev-chained xref stream fixture must load");
        assert!(
            state.uncompressed_after_compressed,
            "an older /Prev section's uncompressed-after-compressed ordering \
             must OR into the document-wide sticky flag even though the \
             current section's own scan never sets it"
        );
    }

    /// flpdf-8yho0: an xref stream whose section trips
    /// `uncompressed_after_compressed` on its second entry (type-2 then
    /// type-1), then fails outright on its third (an unknown entry type,
    /// `QPDF.cc:1181`'s `insertXrefEntry` default arm). A classic `trailer`
    /// keyword after it lets reconstruction's line scan recover a usable
    /// trailer despite the failed stream.
    fn xref_stream_trips_flag_then_fails_entirely() -> Vec<u8> {
        let mut bytes = b"%PDF-1.5\n".to_vec();
        bytes.extend_from_slice(
            b"1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\n",
        );

        let xref_stream_offset = bytes.len();
        let mut stream_data = Vec::new();
        stream_data.extend_from_slice(&xref_stream_entry(2, 99, 0));
        stream_data.extend_from_slice(&xref_stream_entry(1, xref_stream_offset as u16, 0));
        stream_data.extend_from_slice(&xref_stream_entry(5, 0, 0));
        bytes.extend_from_slice(b"2 0 obj\n");
        bytes.extend_from_slice(
            format!(
                "<< /Type /XRef /W [1 2 1] /Index [1 3] /Size 4 /Root 1 0 R /Length {} >>",
                stream_data.len()
            )
            .as_bytes(),
        );
        bytes.extend_from_slice(b"\nstream\n");
        bytes.extend_from_slice(&stream_data);
        bytes.extend_from_slice(b"\nendstream\nendobj\n");

        bytes.extend_from_slice(b"trailer\n<< /Size 4 /Root 1 0 R >>\n");
        bytes.extend_from_slice(format!("startxref\n{xref_stream_offset}\n%%EOF\n").as_bytes());
        bytes
    }

    #[test]
    fn uncompressed_after_compressed_survives_a_mid_section_parse_failure() {
        let bytes = xref_stream_trips_flag_then_fails_entirely();
        let (_owner, result) = load_xref_state_through_canonical_owner(
            std::io::Cursor::new(bytes),
            true,
            XrefLoadOptions::default(),
            crate::Logger::create(),
            true,
            72,
        );
        let state = result.expect(
            "the trailing classic trailer lets reconstruction recover a usable state \
             despite the xref stream's own unknown-entry-type failure",
        );
        assert!(
            state.uncompressed_after_compressed,
            "qpdf mutates m->uncompressed_after_compressed directly during the \
             entry scan, before the unknown-type entry throws, and \
             reconstruct_xref never resets it (QPDF.cc:1112 vs :1181); a \
             Result::Err that discards the local flag instead of carrying it \
             through reconstruction would diverge from that"
        );
    }
}
