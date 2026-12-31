//! Linearization object categories and part assignment.
//!
//! qpdf correspondence: `Lin::ObjUser`, `Lin::ObjCategory`, `Lin::prepare`,
//! `Lin::updateObjectMaps`, `Lin::resolveCompressedObject`, and the part
//! assignment half of `Lin::calculateLinearizationData`
//! (qpdf 12.4.3 `libqpdf/QPDF_linearization.cc:56-440,1383-1640`).
//!
//! qpdf 12.4.2 replaced the per-object user sets of `QPDF_optimization.cc`
//! with one category per object, folded in as each traversal reaches the
//! object. This module is that model for the linearization checker and
//! `--show-linearization`; it keeps qpdf's traversal order because the first
//! frame to reach an object in a traversal is the one that is recorded.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use crate::object_handle::ObjectHandle;
use crate::{Exc, ObjGen, Pdf};

/// qpdf's `obj_category_e`, in priority order (earlier parts win).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Category {
    Root,
    OpenDocument,
    FirstPageShared,
    FirstPagePrivate,
    OtherPageShared,
    OtherPagePrivate,
    ThumbnailShared,
    ThumbnailPrivate,
    PagesObj,
    OutlinesObj,
    Outlines,
    Other,
}

/// qpdf's `Lin::ObjUser`: the traversal that reached an object.
#[derive(Clone, Copy, Debug)]
struct ObjUser {
    category: Category,
    pageno: usize,
}

impl ObjUser {
    fn root() -> Self {
        Self {
            category: Category::Root,
            pageno: 0,
        }
    }

    fn page(pageno: usize) -> Self {
        Self {
            category: if pageno == 0 {
                Category::FirstPagePrivate
            } else {
                Category::OtherPagePrivate
            },
            pageno,
        }
    }

    fn thumb(pageno: usize) -> Self {
        Self {
            category: Category::ThumbnailPrivate,
            pageno,
        }
    }

    fn root_key(key: &[u8]) -> Self {
        let category = match key {
            b"/ViewerPreferences" | b"/PageMode" | b"/Threads" | b"/OpenAction" | b"/AcroForm" => {
                Category::OpenDocument
            }
            b"/Outlines" => Category::Outlines,
            b"/Pages" => Category::PagesObj,
            _ => Category::Other,
        };
        Self {
            category,
            pageno: 0,
        }
    }

    fn trailer_key(key: &[u8]) -> Self {
        Self {
            category: if key == b"/Encrypt" {
                Category::OpenDocument
            } else {
                Category::Other
            },
            pageno: 0,
        }
    }

    fn is_page(&self) -> bool {
        matches!(
            self.category,
            Category::FirstPagePrivate | Category::OtherPagePrivate
        )
    }

    fn obj_category(&self, top: bool) -> ObjCategory {
        if self.is_page() || self.category == Category::ThumbnailPrivate {
            return ObjCategory {
                category: self.category,
                pageno: i32::try_from(self.pageno).unwrap_or(i32::MAX),
            };
        }
        if top && self.category == Category::Outlines {
            return ObjCategory {
                category: Category::OutlinesObj,
                pageno: -1,
            };
        }
        ObjCategory {
            category: self.category,
            pageno: -1,
        }
    }
}

/// qpdf's `Lin::ObjCategory`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ObjCategory {
    category: Category,
    pageno: i32,
}

impl Default for ObjCategory {
    fn default() -> Self {
        Self {
            category: Category::Other,
            pageno: -1,
        }
    }
}

impl ObjCategory {
    pub(crate) fn category(&self) -> Category {
        self.category
    }

    pub(crate) fn pageno(&self) -> i32 {
        self.pageno
    }

    /// Fold in the category implied by one more reference (`ObjCategory::update`).
    fn update(&mut self, other_ou: &ObjUser, top: bool) {
        use Category::*;
        let other = other_ou.obj_category(top);
        let min_category = self.category.min(other.category);
        let max_category = self.category.max(other.category);
        let this_pageno = self.pageno;
        if this_pageno <= 0 || other.pageno <= 0 {
            self.pageno = this_pageno.max(other.pageno);
        } else {
            self.pageno = this_pageno.min(other.pageno);
        }
        self.category = if min_category <= FirstPageShared {
            min_category
        } else if min_category == FirstPagePrivate {
            if max_category == OtherPagePrivate || max_category == OtherPageShared {
                FirstPageShared
            } else {
                FirstPagePrivate
            }
        } else if min_category == OtherPageShared {
            OtherPageShared
        } else if min_category == OtherPagePrivate {
            if max_category == OtherPagePrivate && this_pageno != other.pageno {
                OtherPageShared
            } else {
                OtherPagePrivate
            }
        } else if min_category == ThumbnailShared {
            ThumbnailShared
        } else if min_category == ThumbnailPrivate {
            if max_category == ThumbnailPrivate && this_pageno != other.pageno {
                ThumbnailShared
            } else {
                ThumbnailPrivate
            }
        } else {
            min_category
        };
    }
}

/// The state `Lin::prepare` leaves behind: one category per object and the
/// sorted object numbers each page references.
#[derive(Debug, Default)]
pub(crate) struct LinCategories {
    pub(crate) obj_categories: BTreeMap<ObjGen, ObjCategory>,
    pub(crate) page_objs: Vec<Vec<i32>>,
    /// The pages that `prepare` traversed, in document order.
    pub(crate) pages: Vec<ObjectHandle>,
    /// `linearizationWarning` messages issued during the traversal.
    pub(crate) warnings: Vec<String>,
}

struct Frame {
    ou: ObjUser,
    oh: ObjectHandle,
    top: bool,
}

fn resolve_compressed_object(og: ObjGen, object_stream_data: &BTreeMap<u32, u32>) -> ObjGen {
    u32::try_from(og.get_obj())
        .ok()
        .and_then(|number| object_stream_data.get(&number))
        .and_then(|&stream| i32::try_from(stream).ok())
        .map_or(og, |stream| ObjGen::new(stream, 0))
}

/// Port of `Lin::prepare` (with `skip_stream_parameters` unset, as the
/// checker calls it).
pub(crate) fn prepare<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    object_stream_data: &BTreeMap<u32, u32>,
    allow_changes: bool,
) -> crate::Result<LinCategories> {
    // `/Outlines` repair and `pushInheritedAttributesToPage`.
    let prepared = crate::optimization::Optimization::prepare_pdf(pdf, allow_changes)?;
    let pages = prepared.map(|prepared| prepared.pages).unwrap_or_default();
    prepare_pages(pdf, pages, object_stream_data, None)
}

/// The per-stream answer of qpdf's `skip_stream_parameters` callback: `1`
/// skips `/Length`, `2` also skips `/Filter` and `/DecodeParms`.
pub(crate) type SkipStreamParameters<'a> = &'a mut dyn FnMut(&ObjectHandle) -> crate::Result<i32>;

/// The traversal half of `Lin::prepare`, for pages that the caller already
/// prepared (`/Outlines` repair and `pushInheritedAttributesToPage` done).
/// The writer passes its object-stream assignment and its
/// `skip_stream_parameters` callback (`QPDFWriter.cc:2778-2792`).
pub(crate) fn prepare_pages<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    pages: Vec<ObjectHandle>,
    object_stream_data: &BTreeMap<u32, u32>,
    mut skip_stream_parameters: Option<SkipStreamParameters<'_>>,
) -> crate::Result<LinCategories> {
    // Extra room for objects that are not in the xref table, such as xref
    // streams, linearization dictionaries and hint streams.
    let max_obj = usize::try_from(pdf.get_object_count()?)
        .unwrap_or(usize::MAX)
        .saturating_add(10);

    let mut state = LinCategories {
        page_objs: vec![Vec::new(); pages.len()],
        ..LinCategories::default()
    };
    let mut visited = Vec::new();
    for (pageno, page) in pages.iter().enumerate() {
        update_object_maps(
            &mut state,
            &mut visited,
            max_obj,
            ObjUser::page(pageno),
            page.clone(),
            object_stream_data,
            &mut skip_stream_parameters,
        )?;
    }

    let trailer = pdf.trailer();
    for (key, value) in trailer.try_get_dict_as_map()? {
        if key != b"/Root" && !value.try_is_null()? {
            update_object_maps(
                &mut state,
                &mut visited,
                max_obj,
                ObjUser::trailer_key(&key),
                value,
                object_stream_data,
                &mut skip_stream_parameters,
            )?;
        }
    }

    let root = pdf.root_handle()?;
    for (key, value) in root.try_get_dict_as_map()? {
        if !value.try_is_null()? {
            update_object_maps(
                &mut state,
                &mut visited,
                max_obj,
                ObjUser::root_key(&key),
                value,
                object_stream_data,
                &mut skip_stream_parameters,
            )?;
        }
    }

    let root_og = resolve_compressed_object(root.get_obj_gen(), object_stream_data);
    state
        .obj_categories
        .entry(root_og)
        .or_default()
        .update(&ObjUser::root(), true);

    for objs in &mut state.page_objs {
        objs.sort_unstable();
        objs.dedup();
    }
    state.pages = pages;
    Ok(state)
}

fn update_object_maps(
    state: &mut LinCategories,
    visited: &mut Vec<bool>,
    max_obj: usize,
    first_ou: ObjUser,
    first_oh: ObjectHandle,
    object_stream_data: &BTreeMap<u32, u32>,
    skip_stream_parameters: &mut Option<SkipStreamParameters<'_>>,
) -> crate::Result<()> {
    visited.clear();
    visited.resize(max_obj, false);

    let mut pending = vec![Frame {
        ou: first_ou,
        oh: first_oh,
        top: true,
    }];
    while let Some(cur) = pending.pop() {
        let mut is_page_node = false;
        let mut is_stream = false;
        let mut ssp = 0;

        if cur.oh.is_indirect() {
            let mut og = cur.oh.get_obj_gen();
            let id = og.get_obj();
            let index = usize::try_from(id)
                .ok()
                .filter(|&id| id > 0 && id < visited.len());
            // cov:ignore-start: max_obj leaves room past the document's object count, so every object the document can resolve has an in-range number
            let Some(index) = index else {
                if !cur.oh.try_is_null()? {
                    state.warnings.push(format!(
                        "ignoring unexpected object {} {}",
                        og.get_obj(),
                        og.get_gen()
                    ));
                }
                continue;
            };
            // cov:ignore-end
            if visited[index] {
                continue;
            }
            visited[index] = true;

            if cur.oh.try_is_stream()? {
                is_stream = true;
                if let Some(skip) = skip_stream_parameters.as_mut() {
                    ssp = skip(&cur.oh)?;
                }
            } else {
                // `oh["/Type"]` is qpdf's silent lookup: a non-dictionary
                // has no type and raises no warning.
                cur.oh.try_dereference()?;
                let type_name = cur.oh.with_value(|value| match value {
                    Some(crate::object_handle::ObjectValue::Dictionary(entries)) => {
                        entries.get(b"/Type".as_slice()).cloned()
                    }
                    _ => None,
                });
                let type_is = |name: &[u8]| -> crate::Result<bool> {
                    match &type_name {
                        Some(type_name) => type_name.try_is_name_and_equals(name),
                        None => Ok(false),
                    }
                };
                if type_is(b"Page")? {
                    is_page_node = true;
                    if !cur.top {
                        continue;
                    }
                } else if first_ou.is_page() && type_is(b"Pages")? {
                    continue;
                }
                og = resolve_compressed_object(og, object_stream_data);
            }
            state
                .obj_categories
                .entry(og)
                .or_default()
                .update(&cur.ou, cur.top);
            if cur.ou.is_page() {
                state.page_objs[cur.ou.pageno].push(og.get_obj());
            }
        }

        if let Some(items) = cur.oh.try_as_array()? {
            for item in items {
                pending.push(Frame {
                    ou: cur.ou,
                    oh: item,
                    top: false,
                });
            }
            continue;
        }
        let dict = if is_stream {
            cur.oh.try_get_stream_dict()?
        } else {
            cur.oh.clone()
        };
        dict.try_dereference()?;
        // Classify the keys under the borrow; only the child handles leave it,
        // so no dictionary snapshot is taken per object.
        let Some(entries) = dict.with_value(|value| match value {
            Some(crate::object_handle::ObjectValue::Dictionary(entries)) => Some(
                entries
                    .iter()
                    .map(|(key, child)| (ChildKey::of(key), child.clone()))
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        }) else {
            continue;
        };
        for (key, value) in entries {
            if value.try_is_null()? {
                continue;
            }
            if is_page_node && key == ChildKey::Thumb {
                pending.push(Frame {
                    ou: ObjUser::thumb(cur.ou.pageno),
                    oh: value,
                    top: false,
                });
            } else if is_page_node && key == ChildKey::Parent {
                // Don't traverse back up the page tree.
            } else if ssp >= 1
                && (key == ChildKey::Length
                    || (ssp >= 2 && matches!(key, ChildKey::Filter | ChildKey::DecodeParms)))
            {
                // Don't traverse into stream parameters that will not be written.
            } else {
                pending.push(Frame {
                    ou: cur.ou,
                    oh: value,
                    top: false,
                });
            }
        }
    }
    Ok(())
}

/// The dictionary keys `Lin::prepare` tests while it walks a dictionary.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ChildKey {
    Thumb,
    Parent,
    Length,
    Filter,
    DecodeParms,
    Other,
}

impl ChildKey {
    fn of(key: &[u8]) -> Self {
        match key {
            b"/Thumb" => Self::Thumb,
            b"/Parent" => Self::Parent,
            b"/Length" => Self::Length,
            b"/Filter" => Self::Filter,
            b"/DecodeParms" => Self::DecodeParms,
            _ => Self::Other,
        }
    }
}

/// The object numbers `calculateLinearizationData` assigns to each part.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct LinParts {
    pub(crate) part4: Vec<ObjGen>,
    pub(crate) part6: Vec<ObjGen>,
    pub(crate) part7: Vec<ObjGen>,
    pub(crate) part8: Vec<ObjGen>,
    pub(crate) part9: Vec<ObjGen>,
}

/// The object-number side of qpdf's computed hint data
/// (`c_page_offset_data_`, `c_shared_object_data_`, `c_outline_data_` and
/// `outlines_max_end_`), as `calculateLinearizationData` fills it in for the
/// checker.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct LinHintData {
    /// `CHPageOffsetEntry::nobjects` for each page.
    pub(crate) page_nobjects: Vec<i32>,
    /// The shared objects each page references, as object numbers
    /// (`CHPageOffsetEntry::shared_identifiers` mapped through
    /// `c_shared_object_data_.entries`).
    pub(crate) page_shared_objects: Vec<Vec<i32>>,
    /// `c_outline_data_.first_object`.
    pub(crate) outline_first_object: i32,
    /// `c_outline_data_.nobjects`.
    pub(crate) outline_nobjects: i32,
    /// `outlines_max_end_`: the greatest source end of any outline object.
    pub(crate) outlines_max_end: i64,
}

fn uncompressed_object<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    oh: &ObjectHandle,
    object_stream_data: &BTreeMap<u32, u32>,
) -> crate::Result<ObjectHandle> {
    if oh.try_is_null()? {
        return Ok(oh.clone());
    }
    let stream = u32::try_from(oh.get_obj_gen().get_obj())
        .ok()
        .and_then(|number| object_stream_data.get(&number).copied());
    Ok(match stream {
        Some(stream) => pdf.get_object_handle(crate::ObjectRef::new(stream, 0)),
        None => oh.clone(),
    })
}

/// Port of `calculateLinearizationData` for the checker: assign the prepared
/// objects to linearization parts and compute the hint data that depends only
/// on object numbers.
///
/// `parts` is filled in place so that a caller still sees what was assigned
/// when one of qpdf's consistency checks stops the calculation part way, as
/// qpdf's `--show-linearization` dump does.
pub(crate) fn calculate<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    categories: &LinCategories,
    object_stream_data: &BTreeMap<u32, u32>,
    parts: &mut LinParts,
) -> std::result::Result<LinHintData, LinDataError> {
    let mut uc_page_ogs = Vec::with_capacity(categories.pages.len());
    let mut thumb_ogs = Vec::with_capacity(categories.pages.len());
    for page in &categories.pages {
        let uc = uncompressed_object(pdf, page, object_stream_data)?;
        uc_page_ogs.push(uc.get_obj_gen());
        let thumb = uc.try_get_key(b"/Thumb")?;
        let thumb = uncompressed_object(pdf, &thumb, object_stream_data)?;
        thumb_ogs.push(thumb.get_obj_gen());
    }
    let npages = categories.pages.len();

    *parts = LinParts::default();
    let mut part4a_open_document = Vec::new();
    let mut part6a_first_page_private = Vec::new();
    let mut part6b_first_page_shared = Vec::new();
    let mut part7a_page_objects = vec![Vec::new(); npages];
    let mut part7b_other_page_private = vec![Vec::new(); npages];
    let mut part9a_thumbnail_objects = vec![Vec::new(); npages];
    let mut part9b_thumbnail_private = vec![Vec::new(); npages];
    let mut part9c_thumbnail_shared = Vec::new();
    let mut part9d_other = Vec::new();
    let mut part_outlines_obj = Vec::new();
    let mut part_outlines = Vec::new();

    let root = pdf.root_handle()?;
    let pagemode = root.try_get_key(b"/PageMode")?;
    let outlines_in_first_page =
        pagemode.try_is_name_and_equals(b"UseOutlines")? && root.try_has_key(b"/Outlines")?;

    let page_index = |pageno: i32| -> std::result::Result<usize, LinDataError> {
        // cov:ignore-start: page numbers come from prepare's own page list
        usize::try_from(pageno)
            .ok()
            .filter(|&pageno| pageno < npages)
            .ok_or_else(|| LinDataError::Internal(format!("page number {pageno} out of range")))
        // cov:ignore-end
    };

    let mut hint = LinHintData::default();
    let mut shared_objects = BTreeSet::new();
    let object_end = |pdf: &mut Pdf<R>, og: ObjGen| -> crate::Result<i64> {
        let object = pdf.get_object_handle_by_raw_identity(og.get_obj(), og.get_gen());
        object.try_dereference()?;
        Ok(object.end_offsets().1.max(0))
    };
    for (&og, category) in &categories.obj_categories {
        match category.category() {
            Category::Root => parts.part4.push(og),
            Category::OpenDocument => part4a_open_document.push(og),
            Category::FirstPageShared => {
                shared_objects.insert(og.get_obj());
                part6b_first_page_shared.push(og);
            }
            Category::FirstPagePrivate => {
                let first = *uc_page_ogs
                    .first()
                    .ok_or_else(|| LinDataError::Internal("no pages".to_owned()))?; // cov:ignore: a first-page category needs a page to have reached the object
                if og == first {
                    parts.part6.push(first);
                } else {
                    part6a_first_page_private.push(og);
                }
            }
            Category::OtherPageShared => {
                shared_objects.insert(og.get_obj());
                parts.part8.push(og);
            }
            Category::OtherPagePrivate => {
                let pageno = page_index(category.pageno())?;
                if og == uc_page_ogs[pageno] {
                    part7a_page_objects[pageno].push(uc_page_ogs[pageno]);
                } else {
                    part7b_other_page_private[pageno].push(og);
                }
            }
            Category::ThumbnailPrivate => {
                let pageno = page_index(category.pageno())?;
                if og == thumb_ogs[pageno] {
                    part9a_thumbnail_objects[pageno].push(thumb_ogs[pageno]);
                } else {
                    part9b_thumbnail_private[pageno].push(og);
                }
            }
            Category::ThumbnailShared => part9c_thumbnail_shared.push(og),
            Category::OutlinesObj => {
                part_outlines_obj.push(og);
                hint.outlines_max_end = hint.outlines_max_end.max(object_end(pdf, og)?);
            }
            Category::Outlines => {
                part_outlines.push(og);
                hint.outlines_max_end = hint.outlines_max_end.max(object_end(pdf, og)?);
            }
            Category::PagesObj => parts.part9.push(og),
            Category::Other => part9d_other.push(og),
        }
    }

    if let Some(first) = part_outlines_obj.first() {
        hint.outline_first_object = first.get_obj();
        hint.outline_nobjects = 1;
    } else if let Some(first) = part_outlines.first() {
        hint.outline_first_object = first.get_obj(); // cov:ignore: the /Outlines dictionary is indirect by now, and any user that takes it from the outline part also reaches every item under it
    }
    hint.outline_nobjects += i32::try_from(part_outlines.len()).unwrap_or(i32::MAX);
    hint.page_nobjects = vec![0; npages];

    let stop = |pdf: &Pdf<R>, message: String| {
        LinDataError::Exc(Exc::new(
            crate::ErrorCode::DamagedPdf,
            pdf.input_description(),
            b"",
            i64::try_from(pdf.source_last_offset()).unwrap_or(i64::MAX),
            message.into_bytes(),
        ))
    };

    // cov:ignore-start: the root is the only object that gets the root category, and an indirect trailer /Root always has one
    if parts.part4.len() != 1 {
        return Err(stop(
            pdf,
            "found other than one root while calculating linearization data".to_owned(),
        ));
    }
    // cov:ignore-end
    parts.part4.append(&mut part4a_open_document);

    if parts.part6.len() != 1 {
        return Err(stop(
            pdf,
            "part 6 has other than exactly one object (first page dictionary)".to_owned(),
        ));
    }
    parts.part6.append(&mut part6a_first_page_private);
    parts.part6.append(&mut part6b_first_page_shared);
    if outlines_in_first_page {
        parts.part6.append(&mut part_outlines_obj);
        parts.part6.append(&mut part_outlines);
    }
    hint.page_nobjects[0] = i32::try_from(parts.part6.len()).unwrap_or(i32::MAX);

    for i in 1..npages {
        if part7a_page_objects[i].len() != 1 {
            return Err(stop(pdf, format!("unable to linearize page {i}")));
        }
        parts.part7.append(&mut part7a_page_objects[i]);
        hint.page_nobjects[i] =
            i32::try_from(1 + part7b_other_page_private[i].len()).unwrap_or(i32::MAX);
        parts.part7.append(&mut part7b_other_page_private[i]);
    }

    for i in 0..npages {
        parts.part9.append(&mut part9a_thumbnail_objects[i]);
        parts.part9.append(&mut part9b_thumbnail_private[i]);
    }
    parts.part9.append(&mut part9c_thumbnail_shared);
    if !outlines_in_first_page {
        parts.part9.append(&mut part_outlines_obj);
        parts.part9.append(&mut part_outlines);
    }
    parts.part9.append(&mut part9d_other);

    let num_placed = parts.part4.len()
        + parts.part6.len()
        + parts.part7.len()
        + parts.part8.len()
        + parts.part9.len();
    let num_wanted = categories.obj_categories.len();
    // cov:ignore-start: every categorized object lands in exactly one part above
    if num_placed != num_wanted {
        return Err(stop(
            pdf,
            format!(
                "QPDF::calculateLinearizationData: wrong number of objects placed \
                 (num_placed = {num_placed}; number of objects: {num_wanted}\n\
                 If the file did not generate any other warnings please report this as a bug."
            ),
        ));
    }
    // cov:ignore-end

    // The shared object hint table is part 6 followed by part 8; each page
    // after the first lists the shared objects it references.
    let shared_numbers: BTreeSet<i32> = parts
        .part6
        .iter()
        .chain(&parts.part8)
        .map(|og| og.get_obj())
        .collect();
    hint.page_shared_objects = vec![Vec::new(); npages];
    for i in 1..npages {
        hint.page_shared_objects[i] = categories.page_objs[i]
            .iter()
            .copied()
            .filter(|obj| shared_objects.contains(obj) && shared_numbers.contains(obj))
            .collect();
    }
    Ok(hint)
}

/// Why `calculate_parts` stopped.
#[derive(Debug)]
pub(crate) enum LinDataError {
    /// qpdf's `no_ci_stop_if`, a `damagedPDF` exception.
    Exc(Exc),
    /// A failure of the underlying object layer.
    Core(crate::Error),
    /// A container index qpdf would throw `std::out_of_range` for.
    Internal(String),
}

// cov:ignore-start: prepare has already resolved every object calculate reads, so these lookups do not fail
impl From<crate::Error> for LinDataError {
    fn from(error: crate::Error) -> Self {
        Self::Core(error)
    }
}
// cov:ignore-end

/// Append qpdf's `dumpPart` lines for one part.
pub(crate) fn dump_part(out: &mut String, label: &str, part: &[ObjGen]) {
    use std::fmt::Write;
    let _ = write!(out, "part {label}:");
    if part.is_empty() {
        out.push_str(" none\n");
        return;
    }
    let mut n = 0_usize;
    let mut i = 0_usize;
    while i < part.len() {
        let first = part[i].get_obj();
        let mut last = first;
        while i + 1 < part.len() && i64::from(part[i + 1].get_obj()) == i64::from(last) + 1 {
            i += 1;
            last = part[i].get_obj();
        }
        out.push_str(if n % 10 == 0 { "\n " } else { ", " });
        n += 1;
        let _ = write!(out, "{first}");
        if last > first {
            let _ = write!(out, "-{last}");
        }
        i += 1;
    }
    out.push('\n');
}

/// Append qpdf's "Computed Linearization Part Assignments" section.
pub(crate) fn dump_parts(out: &mut String, parts: &LinParts) {
    out.push_str("\nComputed Linearization Part Assignments\n\n");
    dump_part(out, "4 (root, document open)", &parts.part4);
    dump_part(out, "6 (first page)", &parts.part6);
    dump_part(out, "7 (other pages, private)", &parts.part7);
    dump_part(out, "8 (other pages, shared)", &parts.part8);
    dump_part(out, "9 (everything else)", &parts.part9);
}
