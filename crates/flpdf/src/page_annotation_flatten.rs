//! Annotation flattening: burn annotation appearances into page content.
//!
//! qpdf correspondence: QPDFPageObjectHelper.cc annotation flattening split from the page helper.
//!
//! [`flatten_annotations_on_page_handle`] processes every eligible annotation on a
//! single leaf page:
//!
//! 1. Selects the annotation's `/AP/N` appearance stream (a Form XObject).
//! 2. Delegates qpdf's `/BBox` + `/Matrix` + `/Rect` placement and content
//!    construction to [`crate::AnnotationObjectHelper`].
//! 3. Registers the selected stream in the page `/Resources/XObject` dictionary.
//! 4. Appends the helper's `q\n... cm\n/name Do\nQ\n` content to the page.
//! 5. Removes the annotation from the page `/Annots` array.
//!
//! Test-only malformed-shape fixtures stay below the production boundary; the
//! parsed qpdf route owns all live annotation, appearance, and page mutation.
//!
//! The qpdf document-helper entry point applies this to every leaf page with
//! its caller-supplied required and forbidden annotation-flag masks.

use crate::object_handle::ObjectHandleIdentity;
#[cfg(test)]
use crate::pages::page_content_bytes;
#[cfg(test)]
use crate::ObjectRef;
use crate::{
    AcroFormDocumentHelper, AnnotationObjectHelper, Error, ObjectHandle, PageObjectHelper, Pdf,
    Result,
};
use std::collections::HashSet;
use std::io::{Read, Seek};
use std::rc::Rc;

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

/// Controls which annotations are included in flattening.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FlattenMode {
    #[cfg(test)]
    /// Flatten all annotations that have an appearance, except Hidden ones.
    All,
    #[cfg(test)]
    /// Flatten only annotations that have the Print bit set (and are not Hidden).
    Print,
    #[cfg(test)]
    /// Flatten only annotations that do *not* have the Print bit set
    /// (and are not Hidden or NoView).
    Screen,
    /// qpdf's direct required/forbidden annotation-flag contract.
    #[doc(hidden)]
    Flags {
        required: i64,
        forbidden: i64,
        skip_widgets: bool,
        page_rotate: i32,
    },
}

// ---------------------------------------------------------------------------
// Annotation /F flag bit constants (1-indexed per PDF spec)
// ---------------------------------------------------------------------------
/// Bit 2 (0x02): Hidden — do not display or print.
#[cfg(test)]
const FLAG_HIDDEN: i64 = 0x2;
/// Bit 3 (0x04): Print — print when printing.
#[cfg(test)]
const FLAG_PRINT: i64 = 0x4;
/// Bit 6 (0x20): NoView — do not display on screen.
#[cfg(test)]
const FLAG_NO_VIEW: i64 = 0x20;

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Flatten eligible annotations on one leaf page.
///
/// Returns the number of annotations that were flattened (removed from
/// `/Annots` and burned into the page content).
///
/// # Errors
///
/// - [`Error::Unsupported`] if `page_ref` does not resolve to a `/Type /Page`
///   dictionary.
/// - Any error from canonical ObjectHandle resolution or content-stream decoding.
#[cfg(test)]
fn flatten_annotations_on_page<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    page_ref: ObjectRef,
    mode: FlattenMode,
) -> Result<usize> {
    let page = pdf.get_object_handle(page_ref);
    flatten_annotations_on_page_handle(pdf, page, mode)
}

fn flatten_annotations_on_page_handle<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    page: ObjectHandle,
    mode: FlattenMode,
) -> Result<usize> {
    // ── Step 1: enumerate annotations without reading /Rect ──────────────
    // qpdf's page helper obtains canonical annotation handles first. Keep
    // those exact handles through the eligibility and removal paths: direct
    // annotation dictionaries have no ObjectRef and must not be projected
    // away before the appearance/flag gate. The annotation helper validates
    // /Rect only after that gate, so this route stays lazy and does not
    // materialize /Rect before eligibility is known.
    let annotations = page_annotation_handles(pdf, &page)?;

    // ── Step 2: for each annotation, decide eligibility and collect data ───
    struct AnnotData {
        annotation: ObjectHandle,
        appearance: ObjectHandle,
    }

    let mut candidates: Vec<AnnotData> = Vec::new();
    // Track the exact annotation handles that should be removed from /Annots.
    // This preserves direct dictionaries as well as indirect annotations.
    let mut to_remove: Vec<ObjectHandle> = Vec::new();
    #[cfg(test)]
    let (qpdf_flag_contract, skip_widgets, page_rotate, required_flags, forbidden_flags) =
        match mode {
            FlattenMode::Flags {
                required,
                forbidden,
                skip_widgets,
                page_rotate,
                ..
            } => (true, skip_widgets, page_rotate, required, forbidden),
            _ => (false, false, 0, 0, 0),
        };
    #[cfg(not(test))]
    let (qpdf_flag_contract, skip_widgets, page_rotate, required_flags, forbidden_flags) =
        match mode {
            FlattenMode::Flags {
                required,
                forbidden,
                skip_widgets,
                page_rotate,
                ..
            } => (true, skip_widgets, page_rotate, required, forbidden),
        };

    for annotation in annotations {
        // qpdf resolves the selected appearance stream before reading /F:
        // `QPDFAnnotationObjectHelper::getPageContentForAppearance`'s own
        // top gate is `getAppearanceStream("/N").isStream()`
        // (`QPDFAnnotationObjectHelper.cc:80-82`), and `getFlags()` runs
        // only after that (`:143`). qpdf only retains annotations without
        // any appearance dictionary; once /AP is present, a missing
        // selected /N stream is itself a flattening/removal outcome (for
        // example an unchecked checkbox).
        let appearance_dictionary = {
            let mut helper = AnnotationObjectHelper::new(annotation.clone());
            helper.get_appearance_dictionary()?
        };
        let appearance = {
            let mut helper = AnnotationObjectHelper::new(annotation.clone());
            helper.get_appearance_stream(b"/N")?
        };

        // qpdf resolves /AP/N before reading /Subtype, including when
        // NeedAppearances causes a Widget to be skipped
        // (`QPDFPageDocumentHelper.cc:97-105`). Keep this order so a skipped
        // Widget still observes the canonical appearance-resolution boundary.
        if skip_widgets
            && AnnotationObjectHelper::new(annotation.clone()).get_subtype()? == b"Widget"
        {
            continue;
        }

        // Read /F through the canonical helper. A zero result is also qpdf's
        // fail-soft value for absent/non-integer /F.
        let flags = AnnotationObjectHelper::new(annotation.clone()).get_flags()?;
        #[cfg(test)]
        let hidden = (flags & FLAG_HIDDEN) != 0;
        #[cfg(test)]
        let print_bit = (flags & FLAG_PRINT) != 0;
        #[cfg(test)]
        let no_view = (flags & FLAG_NO_VIEW) != 0;

        let has_appearance = !appearance_dictionary.try_is_null()?;
        appearance.try_dereference()?;
        if appearance.as_stream_dict().is_none() {
            if qpdf_flag_contract && has_appearance {
                to_remove.push(annotation.clone());
            }
            continue;
        }

        // Mode eligibility.
        let eligible = match mode {
            #[cfg(test)]
            FlattenMode::All => !hidden,
            #[cfg(test)]
            FlattenMode::Print => print_bit && !hidden,
            #[cfg(test)]
            FlattenMode::Screen => !print_bit && !hidden && !no_view,
            FlattenMode::Flags {
                required,
                forbidden,
                ..
            } => (flags & forbidden) == 0 && (flags & required) == required,
        };
        if !eligible {
            if qpdf_flag_contract {
                to_remove.push(annotation.clone());
            }
            continue;
        }
        if qpdf_flag_contract {
            to_remove.push(annotation.clone());
        }

        // The retained test-only legacy modes predate qpdf's direct flag API
        // and intentionally preserve their zero-area/inverted-rectangle
        // behavior. The qpdf-shaped helper owns the rectangle and appearance
        // geometry calculation for both paths.
        if !qpdf_flag_contract {
            let rect_value = annotation.try_get_key(b"/Rect")?;
            let has_rect = !rect_value.try_is_null()?;
            if !has_rect {
                continue;
            }
            let rect = AnnotationObjectHelper::new(annotation.clone()).get_rect()?;
            let (llx, urx) = if rect.llx <= rect.urx {
                (rect.llx, rect.urx)
            } else {
                (rect.urx, rect.llx)
            };
            let (lly, ury) = if rect.lly <= rect.ury {
                (rect.lly, rect.ury)
            } else {
                (rect.ury, rect.lly)
            };
            if (urx - llx).abs() < 1e-6 || (ury - lly).abs() < 1e-6 {
                continue;
            }
        }

        candidates.push(AnnotData {
            annotation,
            appearance,
        });
    }

    if candidates.is_empty() && to_remove.is_empty() {
        return Ok(0);
    }

    if candidates.is_empty() {
        if !page.try_is_dictionary()? {
            // cov:ignore-start: repaired PageDocumentHelper snapshots contain leaf dictionaries
            let object_gen = page.get_obj_gen();
            return Err(Error::Unsupported(format!(
                "object {} {} is not a dictionary after flatten",
                object_gen.get_obj(),
                object_gen.get_gen()
            )));
            // cov:ignore-end
        }
        replace_pruned_annots(pdf, &page, &to_remove, qpdf_flag_contract)?; // cov:ignore: llvm-cov maps this covered multiline call terminator to a zero-hit line
        if qpdf_flag_contract {
            // qpdf wraps the page whenever the annotation array changed, even
            // if every selected appearance produced empty drawing content.
            add_qpdf_flatten_contents(pdf, &page, &[])?; // cov:ignore: covered structurally by indirect-contents public fixture
        } // cov:ignore: llvm-cov maps the tested qpdf wrapper branch to this synthetic closing brace
        return Ok(0);
    }

    // The test-only legacy flatten modes still append to a single content
    // stream, but coalescing itself must use the canonical provider-backed
    // page route. Production `Flags` mode uses `add_qpdf_flatten_contents`
    // below and does not need this compatibility-only branch.
    #[cfg(test)]
    if !qpdf_flag_contract {
        PageObjectHelper::from_object_handle(page.clone(), pdf).coalesce_content_streams()?;
    }

    // ── Step 4: Materialize /Resources on the leaf page ────────────────────
    // Resolve inherited resources, then clone them so we can add /XObject
    // entries without mutating shared parent /Resources dicts.
    //
    // Unlike /Resources itself (unconditionally materialized here, matching
    // qpdf's own unconditional `ph.getAttribute("/Resources", true)` at
    // `QPDFPageDocumentHelper.cc:70`), /Resources/XObject is deliberately
    // NOT touched here. qpdf privatizes-or-creates it lazily, once per
    // annotation, only inside the `!content.empty()` branch
    // (`resources.mergeResources("<< /XObject << >> >>"_qpdf)`,
    // `QPDFPageDocumentHelper.cc:123`) -- see Step 5.
    let mut page_helper = PageObjectHelper::from_object_handle(page.clone(), pdf);
    let resources = page_helper.get_attribute(b"/Resources", true)?;
    let resources = if resources.try_is_dictionary()? {
        resources
    } else {
        let replacement = ObjectHandle::dictionary(Vec::new());
        page.replace_key(b"/Resources", replacement.clone())?;
        replacement
    };

    // ── Step 5: Build content appendix and register XObjects ──────────────
    let mut append_bytes: Vec<u8> = Vec::new();
    // Counter for unique XObject name generation (qpdf's `int next_fx = 1`,
    // QPDFPageDocumentHelper.cc:96).
    let mut xobj_counter: usize = 1;

    let mut flattened_count = 0;
    for data in &candidates {
        // Choose a name that collides with nothing already reachable from
        // this page's /Resources. qpdf calls
        // `resources.getUniqueResourceName("/Fxo", next_fx)`
        // (QPDFPageDocumentHelper.cc:119) with no pre-collected name set, so
        // each candidate is tested against `getResourceNames()`
        // (QPDFObjectHandle.cc:1156-1170) -- the union of the keys of *every*
        // dictionary-valued /Resources category, not just /XObject. A page
        // whose /Font (or /ColorSpace, /ExtGState, ...) already holds an
        // /Fxo{n} entry therefore pushes qpdf on to /Fxo{n+1}.
        //
        // `None` mirrors qpdf's null `namesp` argument: the names are
        // recollected for every annotation rather than cached across the
        // loop. (The two are equivalent in output here, because `xobj_counter`
        // only ever advances past the name this iteration registers, so a
        // freshly merged /Fxo entry is never re-proposed. Passing `None` is
        // the faithful translation, not a behavioural requirement.)
        //
        // The counter advances past a rejected (colliding) candidate, but the
        // accepted candidate's number is "the value used, not the next
        // value" -- it only becomes final once this annotation is confirmed
        // to produce content, below.
        let xobj_name = resources.get_unique_resource_name(b"/Fxo", &mut xobj_counter)?;
        // The `/Fxo` prefix and the decimal suffix are both ASCII, so this
        // conversion never substitutes a replacement character.
        let resource_name = String::from_utf8_lossy(&xobj_name);
        let content_result = AnnotationObjectHelper::new(data.annotation.clone())
            .get_page_content_for_appearance_with_flags(
                &resource_name,
                page_rotate,
                required_flags,
                forbidden_flags,
            );
        let content = content_result?;
        if content.is_empty() {
            continue;
        }
        // The candidate name is now committed; the next search starts past it.
        xobj_counter += 1;

        // Register the Form XObject only when qpdf produced drawing content.
        // Privatize an existing indirect /XObject dict, or create one if
        // absent, exactly when qpdf does (QPDFPageDocumentHelper.cc:123):
        // merging an empty placeholder dict into /Resources is qpdf's own
        // idiom for that privatize-or-create step, and ObjectHandle::merge_resources
        // already implements the identical privatization semantics.
        let empty_xobject_placeholder = ObjectHandle::dictionary(vec![(
            b"/XObject".to_vec(),
            ObjectHandle::dictionary(Vec::new()),
        )]);
        // The live merge is intentionally allowed to partially apply before
        // a later category reports an error, matching qpdf's call boundary.
        resources.merge_resources(&empty_xobject_placeholder)?;
        let xobj_dict = resources.try_get_key(b"/XObject")?;

        let xobject = if data.appearance.is_indirect() {
            data.appearance.clone()
        } else {
            pdf.make_indirect_object_handle(data.appearance.clone())?
        };
        xobj_dict.replace_key(&xobj_name, xobject)?;
        append_bytes.extend_from_slice(&content);
        flattened_count += 1;
        #[cfg(test)]
        if !qpdf_flag_contract {
            to_remove.push(data.annotation.clone());
        }
    }

    if flattened_count == 0 {
        if !page.try_is_dictionary()? {
            // cov:ignore-start: repaired PageDocumentHelper snapshots contain leaf dictionaries
            let object_gen = page.get_obj_gen();
            return Err(Error::Unsupported(format!(
                "object {} {} is not a dictionary after flatten",
                object_gen.get_obj(),
                object_gen.get_gen()
            )));
            // cov:ignore-end
        }
        replace_pruned_annots(pdf, &page, &to_remove, qpdf_flag_contract)?; // cov:ignore: llvm-cov maps this covered multiline call terminator to a zero-hit line
        if qpdf_flag_contract {
            add_qpdf_flatten_contents(pdf, &page, &[])?; // cov:ignore: covered structurally by indirect-contents public fixture
        } // cov:ignore: llvm-cov maps the tested qpdf wrapper branch to this synthetic closing brace
        return Ok(0);
    }

    // ── Step 6: Add qpdf-shaped page-content wrappers ─────────────────────
    if qpdf_flag_contract {
        add_qpdf_flatten_contents(pdf, &page, &append_bytes)?;
    }
    #[cfg(test)]
    if !qpdf_flag_contract {
        let page_ref = page
            .object_ref()
            .expect("test-only legacy mode starts from an ObjectRef page");
        let existing_content = page_content_bytes(pdf, page_ref)?;
        let mut new_content = existing_content;
        if !new_content.is_empty() && new_content.last() != Some(&b'\n') {
            new_content.push(b'\n');
        }
        new_content.extend_from_slice(&append_bytes);
        let stream = add_content_stream(pdf, new_content)?;
        page.replace_key(b"/Contents", stream)?;
    }

    // ── Step 8: Remove flattened annotations from /Annots ─────────────────
    replace_pruned_annots(pdf, &page, &to_remove, qpdf_flag_contract)?; // cov:ignore: llvm-cov maps this covered multiline call terminator to a zero-hit line

    Ok(flattened_count)
}

fn replace_pruned_annots<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    page: &ObjectHandle,
    to_remove: &[ObjectHandle],
    preserve_indirect_holder: bool,
) -> Result<()> {
    let old_annots = page.try_get_key(b"/Annots")?;
    let new_annots = build_pruned_annots_array_from_handle(page, to_remove)?;
    if new_annots
        .try_array_len()?
        .is_some_and(|length| length == 0)
    {
        page.remove_key(b"/Annots")?;
    } else if preserve_indirect_holder {
        if let Some(array_ref) = old_annots.object_ref() {
            pdf.replace_object(array_ref, new_annots)?;
        } else {
            page.replace_key(b"/Annots", new_annots)?;
        }
    } else {
        page.replace_key(b"/Annots", new_annots)?;
    }
    Ok(())
}

fn add_qpdf_flatten_contents<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    page: &ObjectHandle,
    append_bytes: &[u8],
) -> Result<()> {
    let before = add_content_stream(pdf, b"q\n".to_vec())?;
    let mut after = b"\nQ\n".to_vec();
    after.extend_from_slice(append_bytes);
    let after = add_content_stream(pdf, after)?;
    let old = page.try_get_key(b"/Contents")?;
    let old_items = old.try_as_array()?;
    let mut contents = vec![before];
    if let Some(items) = old_items {
        contents.extend(items);
    } else if !old.try_is_null()? {
        contents.push(old);
    }
    contents.push(after);
    page.replace_key(b"/Contents", ObjectHandle::array(contents))?;
    Ok(())
}

fn add_content_stream<R: Read + Seek>(pdf: &mut Pdf<R>, data: Vec<u8>) -> Result<ObjectHandle> {
    // qpdf appends flatten wrappers with `QPDF::newStream(std::string)`
    // (`QPDFPageDocumentHelper.cc:155-156`), whose buffer overload installs
    // the live `/Length` boundary through `replaceStreamData`. Keep the same
    // document-owned construction path here so JSON inspection observes the
    // stream dictionary qpdf created, not a raw stream with a missing length.
    pdf.new_stream_with_data(Rc::new(data))
}

/// Flatten eligible annotations on every leaf page in the document.
///
/// Returns the total number of annotations flattened across all pages.
///
/// # Errors
///
/// Propagates errors from qpdf page-list preparation or page annotation
/// processing.
#[cfg(test)]
fn flatten_annotations<R: Read + Seek>(pdf: &mut Pdf<R>, mode: FlattenMode) -> Result<usize> {
    let page_refs = crate::pages::page_refs(pdf)?;
    let mut total = 0;
    for page_ref in page_refs {
        total += flatten_annotations_on_page(pdf, page_ref, mode)?;
    }
    Ok(total)
}

/// qpdf `QPDFPageDocumentHelper::flattenAnnotations` boundary.
#[allow(
    clippy::mutable_key_type,
    reason = "the association set keys only on canonical ObjectHandle allocation identity"
)]
pub(crate) fn flatten_annotations_qpdf<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    required_flags: i64,
    forbidden_flags: i64,
) -> Result<()> {
    let need_appearances = acroform_need_appearances(pdf)?;
    if need_appearances {
        // qpdf warns on the catalog's /AcroForm handle before skipping its
        // Widget annotations (`QPDFPageDocumentHelper.cc:55-64`). Keep the
        // object description on the warning so the job records the same
        // recoverable condition and returns qpdf's warning status.
        let root = pdf.root_handle()?;
        root.try_get_key(b"/AcroForm")?.warn_if_possible(
            "document does not have updated appearance streams, so form fields will not be flattened",
        )?;
    }
    // qpdf enumerates pages only after the AcroForm analysis and
    // NeedAppearances warning. Keep the returned helpers live through the
    // per-page resource, annotation, and content mutations.
    let page_handles = crate::PageDocumentHelper::new(pdf).get_all_pages()?;
    let default_resources = acroform_default_resources(pdf)?;
    // qpdf resolves the Widget's field helper from one cached
    // AcroFormDocumentHelper analysis before asking it for `/DR`. Build the
    // same live-identity set once, before page/resource mutation begins, so
    // every page uses the same qpdf association boundary without an O(pages²)
    // re-analysis.
    let field_annotation_ids = if !need_appearances && default_resources.is_some() {
        Some(acroform_annotation_identities(pdf)?)
    } else {
        None
    };
    for page in page_handles {
        materialize_page_resources(pdf, &page)?;
        if !need_appearances {
            if let Some(default_resources) = default_resources.as_ref() {
                let field_annotation_ids = field_annotation_ids
                    .as_ref()
                    .expect("default resources require the association set");
                merge_widget_default_resources_on_page_with_associations(
                    pdf,
                    &page,
                    default_resources,
                    field_annotation_ids,
                )?;
            }
        }
        let page_rotate = direct_page_rotate(&page)?;
        flatten_annotations_on_page_handle(
            pdf,
            page,
            FlattenMode::Flags {
                required: required_flags,
                forbidden: forbidden_flags,
                skip_widgets: need_appearances,
                page_rotate,
            },
        )?; // cov:ignore: helper error propagation has no distinct observable branch
    }
    if !need_appearances {
        remove_acroform(pdf)?;
    }
    Ok(())
}

fn direct_page_rotate(page: &ObjectHandle) -> Result<i32> {
    if !page.try_is_dictionary()? {
        return Ok(0); // cov:ignore: repaired page snapshot is always a dictionary
    }
    let rotate = page.try_get_key(b"/Rotate")?;
    Ok(rotate
        .try_as_integer()?
        .and_then(|value| i32::try_from(value).ok())
        .unwrap_or(0))
}

fn materialize_page_resources<R: Read + Seek>(pdf: &mut Pdf<R>, page: &ObjectHandle) -> Result<()> {
    // `getAttribute("/Resources", true)` may yield a malformed value. qpdf
    // replaces that value with an empty dictionary instead of rejecting the
    // whole flattening operation.
    let resources = {
        let mut helper = PageObjectHelper::from_object_handle(page.clone(), pdf);
        match helper.get_attribute(b"/Resources", true) {
            Ok(resources) if resources.try_is_dictionary()? => resources,
            Ok(_) => ObjectHandle::dictionary(Vec::new()),
            // cov:ignore-start: public page walk rejects malformed inherited-resource errors first
            Err(Error::Unsupported(message)) if message.contains("/Resources") => {
                ObjectHandle::dictionary(Vec::new())
            }
            // cov:ignore-end
            Err(error) => return Err(error), // cov:ignore: non-Resources page-walk failures propagate unchanged
        }
    };
    // cov:ignore-start: public page traversal guarantees a page dictionary at this boundary
    if !page.try_is_dictionary()? {
        let object_gen = page.get_obj_gen();
        return Err(Error::Unsupported(format!(
            "object {} {} is not a page dictionary",
            object_gen.get_obj(),
            object_gen.get_gen()
        ))); // cov:ignore: repaired page snapshot is always a dictionary
    }
    // cov:ignore-end
    page.replace_key(b"/Resources", resources)?;
    Ok(())
}

/// Return the canonical annotation handles on a page.
///
/// qpdf's `QPDFPageObjectHelper::getAnnotations` does not inspect annotation
/// fields such as `/Rect`; those are read later by
/// `QPDFAnnotationObjectHelper::getPageContentForAppearance`, after the
/// flags gate. Keep the handle-native result here so direct dictionaries are
/// available to every flattening consumer.
fn page_annotation_handles<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    page: &ObjectHandle,
) -> Result<Vec<ObjectHandle>> {
    let mut page_helper = PageObjectHelper::from_object_handle(page.clone(), pdf);
    page_helper.get_annotation_handles(None)
}

/// Returns the AcroForm `/DR` handle, unresolved.
///
/// qpdf never reads `/DR` eagerly: `ff.getDefaultResources()`
/// (`QPDFFormFieldObjectHelper.cc:191-193`, a bare `getKey("/DR")` with no
/// dereference) is only ever called from inside
/// `flattenAnnotationsForPage`'s per-annotation loop
/// (`QPDFPageDocumentHelper.cc:108,115`), gated on `process`, which is
/// `false` for every Widget whenever `/NeedAppearances` is true
/// (`:100-103`) -- so a malformed or unreadable indirect `/DR` is never
/// even touched in that case. Resolving here unconditionally would abort
/// or warn during flattening even when `/NeedAppearances` means the value
/// is never needed; the caller must resolve lazily, only once it knows
/// resource merging will actually run.
fn acroform_default_resources<R: Read + Seek>(pdf: &mut Pdf<R>) -> Result<Option<ObjectHandle>> {
    // `root_handle` accepts a direct trailer /Root; a missing/dangling/
    // non-dictionary root degrades to "no default resources" the same way
    // the pre-existing `root_ref()`-based check did.
    let Ok(root) = pdf.root_handle() else {
        return Ok(None); // cov:ignore: a parsed Pdf always has a resolvable root
    };
    let acroform = root.try_get_key(b"/AcroForm")?;
    if !acroform.try_is_dictionary()? {
        return Ok(None);
    }
    let resources = acroform.try_get_key(b"/DR")?;
    // Presence only: qpdf reads `/DR` inside the per-annotation loop, after
    // the `/NeedAppearances` widget skip and the `as.isStream()` gate
    // (`QPDFPageDocumentHelper.cc:100-115`, `getDefaultResources` ->
    // `getFieldFromAcroForm("/DR")` at `QPDFFormFieldObjectHelper.cc:190-194`).
    // A resolving check here would dereference `/DR` for documents where qpdf
    // never touches it. The caller dereferences before merging. An
    // unresolved indirect `/DR` is therefore present without being resolved;
    // `is_null` (which dereferences, as qpdf's `isNull` does) only sees
    // direct or already-resolved values.
    Ok((!resources.is_resolved() || !resources.peek_is_null()).then_some(resources))
}

/// Resolve every item of an array-shaped resource category, matching
/// qpdf's own dereferencing.
///
/// `isScalar()` (`QPDFObjectHandle.cc:450-453`) dereferences before
/// checking, so an unresolved indirect array item would otherwise be
/// misclassified as non-scalar by [`ObjectHandle::merge_resources`]'s
/// non-resolving `is_scalar` check and silently dropped from
/// dedup/append, instead of being recognized as already present (or
/// carried across) by value.
fn resolve_array_item_handles(array: &ObjectHandle) -> Result<()> {
    let Some(items) = array.try_as_array()? else {
        return Ok(());
    };
    for (index, item) in items.into_iter().enumerate() {
        let terminal = item.clone();
        terminal.try_dereference()?;
        if !terminal.is_same_object_as(&item) {
            array.set_array_item(index, terminal)?;
        }
    }
    Ok(())
}

/// Resolve exactly what [`ObjectHandle::merge_resources`] will inspect, one
/// DR category at a time in DR's own iteration order, and pre-resolve
/// array items for a category that will undergo an array-merge.
///
/// qpdf's `mergeResources` (`QPDFObjectHandle.cc:1080`,
/// `for (auto const& o_top: other.ditems())`) is a single loop over the
/// *source* (DR)'s own top-level categories, in DR's key order (a
/// `std::map`, so qpdf's own order is lexicographic by key -- matching
/// this dictionary's `BTreeMap` iteration order). For each category it
/// resolves that source value, then -- only if the destination already
/// has that same key -- resolves and processes the destination value,
/// before moving to the next category. Splitting source and matching-
/// destination resolution into two whole-dictionary passes (as an
/// earlier revision of this function did) changes which malformed object
/// is reached first on doubly-malformed input, altering the diagnostics
/// and the propagated error qpdf would produce; interleaving per category
/// here keeps that order faithful. A destination category DR does not
/// also have is never inspected -- resolving every destination category
/// unconditionally would abort or warn on an unrelated malformed category
/// (for example a destination `/ColorSpace` when DR has only `/Font`)
/// that qpdf itself never touches.
///
/// qpdf's array branch, unlike its dictionary branch, mutates a shared
/// indirect array in place rather than privatizing it first
/// (`QPDFObjectHandle.cc:1130-1147` has no `isIndirect()`/`shallowCopy()` step
/// the way the dictionary branch does at `:1093`). A later category can still
/// fail after an earlier array-shaped category was already mutated; entries
/// merged before the failing one stay installed.
fn resolve_matched_category_handles(
    resources: &ObjectHandle,
    default_resources: &ObjectHandle,
) -> Result<()> {
    let dest_entries = resources.try_as_dictionary()?.unwrap_or_default();
    let source_entries = default_resources.try_as_dictionary()?.unwrap_or_default();
    for (category, source_value) in source_entries {
        let source_terminal = source_value.clone();
        source_terminal.try_dereference()?;
        if !source_terminal.is_same_object_as(&source_value) {
            default_resources.replace_key(&category, source_terminal.clone())?;
        }
        let Some(dest_value) = dest_entries.get(&category) else {
            continue;
        };
        let dest_terminal = dest_value.clone();
        dest_terminal.try_dereference()?;
        if !dest_terminal.is_same_object_as(dest_value) {
            resources.replace_key(&category, dest_terminal.clone())?;
        }
        if dest_terminal.try_is_array()? && source_terminal.try_is_array()? {
            resolve_array_item_handles(&dest_terminal)?;
            resolve_array_item_handles(&source_terminal)?;
        }
    }
    Ok(())
}

/// Return the live Widget identities that qpdf's AcroForm analysis associates
/// with a field. This includes qpdf's orphan-Widget self-association when a
/// visible `/AcroForm/Fields` key exists, but is empty when that key is absent
/// (`QPDFAcroFormDocumentHelper.cc:241-282`).
#[allow(
    clippy::mutable_key_type,
    reason = "ObjectHandleIdentity hashes only the retained canonical allocation pointer"
)]
fn acroform_annotation_identities<R: Read + Seek>(
    pdf: &mut Pdf<R>,
) -> Result<HashSet<ObjectHandleIdentity>> {
    let mut helper = AcroFormDocumentHelper::new(pdf)?;
    let identities: HashSet<_> = helper
        .canonical_annotation_to_field_handles()?
        .into_iter()
        .map(|(annotation, _field)| annotation.identity_key())
        .collect();
    Ok(identities)
}

/// Test-facing convenience wrapper that uses the same association analysis as
/// the production flatten path.
#[cfg(test)]
#[allow(
    clippy::mutable_key_type,
    reason = "the test wrapper preserves the production canonical identity set"
)]
fn merge_widget_default_resources_on_page<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    page_ref: ObjectRef,
    default_resources: &ObjectHandle,
) -> Result<()> {
    let field_annotation_ids = acroform_annotation_identities(pdf)?;
    let page = pdf.get_object_handle(page_ref);
    merge_widget_default_resources_on_page_with_associations(
        pdf,
        &page,
        default_resources,
        &field_annotation_ids,
    )
}

#[allow(
    clippy::mutable_key_type,
    reason = "the merge gate compares only canonical ObjectHandle allocation identity"
)]
fn merge_widget_default_resources_on_page_with_associations<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    page: &ObjectHandle,
    default_resources: &ObjectHandle,
    field_annotation_ids: &HashSet<ObjectHandleIdentity>,
) -> Result<()> {
    for annotation in page_annotation_handles(pdf, page)? {
        let mut annotation_object_helper = AnnotationObjectHelper::new(annotation.clone());
        if annotation_object_helper.get_subtype()? != b"Widget" {
            continue;
        }
        let appearance = annotation_object_helper.get_appearance_stream(b"/N")?;
        if appearance.try_is_null()? {
            continue;
        }
        if !field_annotation_ids.contains(&annotation.identity_key()) {
            // qpdf still obtains the appearance stream before asking the null
            // field helper for `/DR`. Keep that ordering so an inline `/AP/N`
            // is materialized by the compatibility boundary even when
            // `analyze()` skipped the orphan-widget fallback because
            // `/AcroForm/Fields` is absent; only the `/DR` merge is gated.
            continue;
        }
        appearance.try_dereference()?;
        let Some(appearance_dict) = appearance.as_stream_dict() else {
            continue; // cov:ignore: get_appearance_stream returns null for every non-stream AP/N value before this defensive type gate
        };
        let resources = appearance_dict.try_get_key(b"/Resources")?;
        // qpdf privatizes an indirect appearance /Resources before merging DR
        // in (`QPDFPageDocumentHelper.cc:108-113`): the merge target must be
        // a private, direct copy so `mergeResources` -- which mutates its
        // receiver in place -- never writes into an object another
        // appearance stream (or anything else) might also reference. This
        // runs unconditionally on any indirect /Resources, even a malformed
        // (non-dictionary) one: qpdf's own `isIndirect()` check precedes any
        // dictionary check, and `mergeResources` itself is a safe no-op on a
        // non-dictionary receiver (`QPDFObjectHandle.cc:1066-1068`).
        //
        // `is_indirect()` is read before resolution -- it reflects how
        // /Resources was *stored*, matching qpdf's `getKey` result -- but
        // `shallow_copy` (unlike qpdf's self-resolving `shallowCopy`) reads
        // whatever value is already resolved and does not fetch on its own,
        // so the handle must be resolved to its terminal value first.
        let was_indirect = resources.is_indirect();
        resources.try_dereference()?;
        let resources = if was_indirect {
            let privatized = resources.shallow_copy()?;
            appearance_dict.replace_key(b"/Resources", privatized.clone())?;
            privatized
        } else {
            resources
        };
        if !resources.try_is_dictionary()? {
            continue;
        }
        // Lazy: qpdf only ever reads /DR from inside this same per-widget
        // merge path (see acroform_default_resources's doc), so resolving
        // it earlier than this would touch a value flattening may not need.
        if !default_resources.try_is_dictionary()? {
            continue;
        }
        // See resolve_matched_category_handles's doc for why this resolves
        // source and matching-destination categories interleaved, one DR
        // category at a time, rather than in two whole-dictionary passes.
        resolve_matched_category_handles(&resources, default_resources)?;
        resources.merge_resources(default_resources)?;
    }
    Ok(())
}

fn acroform_need_appearances<R: Read + Seek>(pdf: &mut Pdf<R>) -> Result<bool> {
    let mut helper = AcroFormDocumentHelper::new(pdf)?;
    helper.get_need_appearances()
}

fn remove_acroform<R: Read + Seek>(pdf: &mut Pdf<R>) -> Result<()> {
    // qpdf's `flattenAnnotations` tail is
    // `this->qpdf.getRoot().removeKey("/AcroForm")`
    // (`QPDFPageDocumentHelper.cc:76-78`), and `getRoot()` throws
    // "unable to find /Root dictionary" for a missing or non-dictionary root
    // (`QPDF.cc:2355-2360`). Propagate that instead of treating an
    // unresolvable root as a silent no-op: `getAllPages()` skips its own
    // `getRoot()` once the page list is cached (`QPDF_pages.cc:41-47` guards
    // on `m->all_pages.empty()`), so this tail is the boundary that reports a
    // catalog invalidated after the walk.
    let root = pdf.root_handle()?;
    root.remove_key(b"/AcroForm")?;
    // qpdf's own `flattenAnnotations` (`QPDFPageDocumentHelper.cc:56-77`)
    // analyzes through a scope-local `QPDFAcroFormDocumentHelper` that goes
    // out of scope on return, so a later step (e.g. `flattenRotation`'s
    // `make_afdh()`, `QPDFJob.cc:2185-2193`) always constructs a fresh
    // helper that observes this removal. `Pdf::acroform_cache` is shared
    // across every `AcroFormDocumentHelper::new()` call for this source, so
    // it must be invalidated here to reproduce that same "no stale analysis
    // survives /AcroForm removal" guarantee.
    *pdf.acroform_cache.borrow_mut() = None;
    Ok(())
}

// ---------------------------------------------------------------------------
// Test-only malformed fixture helpers
// ---------------------------------------------------------------------------

/// Build the pruned `/Annots` array, removing the exact handles in
/// `to_remove`.
///
/// Resolves the live page handle rather than projecting the array through
/// `ObjectRef`s. Direct dictionaries are therefore compared by canonical
/// handle identity and retained directly; indirect entries retain their
/// original references.
fn build_pruned_annots_array_from_handle(
    page: &ObjectHandle,
    to_remove: &[ObjectHandle],
) -> Result<ObjectHandle> {
    let annots = page.try_get_key(b"/Annots")?;
    let Some(annots_arr) = annots.try_as_array()? else {
        return Ok(ObjectHandle::array(Vec::new()));
    };
    let mut pruned = Vec::with_capacity(annots_arr.len());
    for entry in annots_arr {
        if annotation_is_marked_for_removal(&entry, to_remove) {
            continue;
        }
        pruned.push(entry);
    }

    Ok(ObjectHandle::array(pruned))
}

#[cfg(test)]
fn build_pruned_annots_array<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    page_ref: ObjectRef,
    to_remove: &[ObjectHandle],
) -> Result<ObjectHandle> {
    let page = pdf.get_object_handle(page_ref);
    build_pruned_annots_array_from_handle(&page, to_remove)
}

/// Return whether an annotation handle is one of the qpdf removal candidates.
///
/// Kept as a small named predicate so the identity rule remains visible at
/// the canonical-handle boundary rather than being replaced by an
/// `ObjectRef`-only comparison.
fn annotation_is_marked_for_removal(annotation: &ObjectHandle, to_remove: &[ObjectHandle]) -> bool {
    to_remove
        .iter()
        .any(|candidate| candidate.is_same_object_as(annotation))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::{page_content_bytes, page_refs};
    use crate::pipeline::PipelineHandle;
    use crate::writer::write_qpdf_to_memory;
    use crate::{ObjectRef, Pdf};
    use std::io::Cursor;

    fn page_helper_for_ref(
        pdf: &mut Pdf<Cursor<Vec<u8>>>,
        page_ref: ObjectRef,
    ) -> PageObjectHelper<'_, Cursor<Vec<u8>>> {
        let page = pdf.get_object_handle(page_ref);
        PageObjectHelper::from_object_handle(page, pdf)
    }

    /// `acroform_default_resources` reports presence only. qpdf reaches `/DR`
    /// through `ff.getDefaultResources()` (`QPDFFormFieldObjectHelper.cc:190-194`,
    /// a bare `getKey("/DR")`), and that call sits inside
    /// `flattenAnnotationsForPage`'s per-annotation loop
    /// (`QPDFPageDocumentHelper.cc:108,115`) behind the `process` and
    /// `as.isStream()` gates, so a document whose widgets are all skipped never
    /// dereferences it. Probed with qpdf 11.9.0 on a `/NeedAppearances true`
    /// file whose `/DR` points at an unparseable object: `--flatten-annotations=all`
    /// emits the stream-recovery warnings for the appearance object first, while
    /// a resolving check here moves `/DR`'s diagnostics ahead of them.
    #[test]
    fn acroform_default_resources_does_not_dereference_an_indirect_dr() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"%PDF-1.6\n");
        let mut offsets: Vec<(u32, u64)> = Vec::new();
        for (num, body) in [
            (
                1u32,
                b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /DR 4 0 R >> >>".to_vec(),
            ),
            (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec()),
            (
                3,
                b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>".to_vec(),
            ),
            (4, b"<< /Font << /F1 5 0 R >> >>".to_vec()),
        ] {
            offsets.push((num, bytes.len() as u64));
            bytes.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
            bytes.extend_from_slice(&body);
            bytes.extend_from_slice(b"\nendobj\n");
        }
        let startxref = bytes.len();
        bytes.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for (_, off) in &offsets {
            bytes.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        bytes.extend_from_slice(
            format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{startxref}\n%%EOF\n")
                .as_bytes(),
        );

        let mut pdf = Pdf::open(Cursor::new(bytes)).expect("open the /DR fixture");
        let resources = acroform_default_resources(&mut pdf)
            .expect("presence check succeeds")
            .expect("/DR is present");
        assert!(
            !resources.is_resolved(),
            "the presence check must leave an indirect /DR unresolved"
        );
    }

    #[test]
    fn resolve_array_item_handles_propagates_an_unresolved_child_error() {
        resolve_array_item_handles(&ObjectHandle::integer(1)).unwrap();
        let array = ObjectHandle::array(vec![ObjectHandle::new_indirect_unresolved(
            ObjectRef::new(99, 0),
            -1,
        )]);
        let error = resolve_array_item_handles(&array).unwrap_err();
        assert!(matches!(
            error,
            Error::Internal(ref message) if message == "object 99 0 belongs to a dropped PDF"
        ));
    }

    #[test]
    fn qpdf_document_flatten_empty_page_exercises_public_contract() {
        let mut pdf = Pdf::open(Cursor::new(build_pdf("", &[]))).unwrap();
        flatten_annotations_qpdf(&mut pdf, 0, 0x3).unwrap();
        let page = pdf.get_object_handle(ObjectRef::new(3, 0));
        page.try_is_scalar().unwrap();
        let resources = page.try_get_key(b"/Resources").unwrap();
        resources.try_is_scalar().unwrap();
        assert!(resources.peek_as_dictionary().is_some());
    }

    #[test]
    fn public_qpdf_flatten_copies_a_raw_generation_page_handle() {
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Link /Rect [0 0 100 20] /AP << /N 5 0 R >> >>",
        );
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body);
        let mut pdf = Pdf::open(Cursor::new(build_pdf(
            "",
            &[(n4, obj4_bytes), (n5, obj5_bytes)],
        )))
        .expect("open source with an appearance annotation");

        let raw_page_ref = ObjectRef::new(17, 65_535);
        let raw_page = ObjectHandle::dictionary(vec![
            (b"/Type".to_vec(), ObjectHandle::name(b"Page".to_vec())),
            (
                b"/Parent".to_vec(),
                pdf.get_object_handle(ObjectRef::new(2, 0)),
            ),
            (
                b"/MediaBox".to_vec(),
                ObjectHandle::array(vec![
                    ObjectHandle::integer(0),
                    ObjectHandle::integer(0),
                    ObjectHandle::integer(612),
                    ObjectHandle::integer(792),
                ]),
            ),
            (
                b"/Annots".to_vec(),
                ObjectHandle::array(vec![pdf.get_object_handle(ObjectRef::new(4, 0))]),
            ),
        ]);
        pdf.replace_object(raw_page_ref, raw_page)
            .expect("install raw-generation page");
        let pages_root = pdf.get_object_handle(ObjectRef::new(2, 0));
        pages_root
            .replace_key(
                b"/Kids",
                ObjectHandle::array(vec![pdf.get_object_handle(raw_page_ref)]),
            )
            .expect("select raw-generation page");
        pages_root
            .replace_key(b"/Count", ObjectHandle::integer(1))
            .expect("update page count");

        crate::PageDocumentHelper::new(&mut pdf)
            .flatten_annotations()
            .expect("flatten the raw-generation page");

        let pages = crate::PageDocumentHelper::new(&mut pdf)
            .get_all_pages()
            .expect("read the flattened raw page");
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].get_obj_gen(), crate::QpdfObjGen::new(17, 65_535));
        assert_eq!(pages[0].object_ref(), None);
        assert!(
            pages[0]
                .try_get_key(b"/Annots")
                .unwrap()
                .try_is_null()
                .unwrap(),
            "the selected appearance annotation must be removed"
        );
        assert!(
            !pages[0]
                .try_get_key(b"/Contents")
                .unwrap()
                .try_is_null()
                .unwrap(),
            "the selected appearance must be appended to page contents"
        );
    }

    #[test]
    fn direct_page_rotate_resolves_an_indirect_integer() {
        let mut pdf = Pdf::open(Cursor::new(build_pdf("", &[]))).unwrap();
        let page_ref = ObjectRef::new(3, 0);
        let page = pdf.get_object_handle(page_ref);
        page.try_is_scalar().unwrap();
        let rotate = pdf.get_object_handle(ObjectRef::new(4, 0));
        page.replace_key(b"/Rotate", rotate)
            .expect("page must be mutable");
        pdf.replace_object(ObjectRef::new(4, 0), ObjectHandle::integer(270))
            .expect("indirect rotate value must be replaceable");

        assert_eq!(direct_page_rotate(&page).unwrap(), 270);
    }

    #[test]
    fn acroform_need_appearances_reads_a_direct_boolean() {
        let mut pdf = Pdf::open(Cursor::new(build_pdf("", &[]))).unwrap();
        let root_ref = pdf.root_ref().expect("fixture catalog must exist");
        let root = pdf.get_object_handle(root_ref);
        root.try_is_scalar().unwrap();
        root.replace_key(
            b"/AcroForm",
            ObjectHandle::dictionary(vec![(
                b"/NeedAppearances".to_vec(),
                ObjectHandle::boolean(true),
            )]),
        )
        .unwrap();

        assert!(acroform_need_appearances(&mut pdf).unwrap());

        flatten_annotations_qpdf(&mut pdf, 0, 0x3).unwrap();
        let diagnostics = pdf.repair_diagnostics();
        assert!(!diagnostics.entries().iter().any(|diagnostic| {
            diagnostic.message_string() == "document does not have updated appearance streams, so form fields will not be flattened" // cov:ignore: test-only assertion line is not part of production execution
        }));
    }

    #[test]
    fn qpdf_document_flatten_propagates_need_appearances_warning_sink_failure() {
        let mut pdf = Pdf::open(Cursor::new(build_pdf("", &[]))).unwrap();
        let acroform_ref = ObjectRef::new(4, 0);
        pdf.replace_object(
            acroform_ref,
            ObjectHandle::dictionary(vec![(
                b"/NeedAppearances".to_vec(),
                ObjectHandle::boolean(true),
            )]),
        )
        .unwrap();
        let root = pdf.get_object_handle(ObjectRef::new(1, 0));
        root.try_is_scalar().unwrap();
        root.replace_key(b"/AcroForm", pdf.get_object_handle(acroform_ref))
            .unwrap();

        let logger = crate::QPDFLogger::create();
        logger.set_warn(Some(PipelineHandle::new(
            crate::pipeline::test_support::NthWriteFailure::new(1),
        )));
        pdf.set_logger(logger);

        assert!(matches!(
            flatten_annotations_qpdf(&mut pdf, 0, 0x3),
            Err(Error::System(message)) if message == "sink write failure 1"
        ));
    }

    #[test]
    fn build_pruned_annots_array_treats_a_non_array_as_empty() {
        let mut pdf = Pdf::open(Cursor::new(build_pdf("", &[]))).unwrap();
        let page = pdf.get_object_handle(ObjectRef::new(3, 0));
        page.try_is_scalar().unwrap();
        page.replace_key(b"/Annots", ObjectHandle::integer(7))
            .unwrap();

        let pruned = build_pruned_annots_array(&mut pdf, ObjectRef::new(3, 0), &[]).unwrap();
        assert!(pruned.peek_as_array().unwrap().is_empty());
    }

    #[test]
    fn qpdf_flatten_merges_an_indirect_default_resource_category() {
        let mut pdf = Pdf::open(Cursor::new(build_pdf("/Annots [4 0 R]", &[]))).unwrap();
        let root = pdf.get_object_handle(ObjectRef::new(1, 0));
        root.try_is_scalar().unwrap();
        root.replace_key(
            b"/AcroForm",
            ObjectHandle::dictionary(vec![(b"/Fields".to_vec(), ObjectHandle::array(Vec::new()))]),
        )
        .unwrap();

        pdf.replace_object(ObjectRef::new(7, 0), ObjectHandle::dictionary(Vec::new()))
            .unwrap();
        let font_category = ObjectHandle::dictionary(vec![(
            b"/F1".to_vec(),
            pdf.get_object_handle(ObjectRef::new(7, 0)),
        )]);
        pdf.replace_object(ObjectRef::new(6, 0), font_category)
            .unwrap();
        let appearance = ObjectHandle::direct_stream(
            ObjectHandle::dictionary(vec![(
                b"/Resources".to_vec(),
                ObjectHandle::dictionary(vec![(
                    b"/Font".to_vec(),
                    ObjectHandle::dictionary(Vec::new()),
                )]),
            )]),
            Rc::new(Vec::new()),
        );
        pdf.replace_object(ObjectRef::new(5, 0), appearance)
            .unwrap();
        let widget = ObjectHandle::dictionary(vec![
            (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
            (
                b"/AP".to_vec(),
                ObjectHandle::dictionary(vec![(
                    b"/N".to_vec(),
                    pdf.get_object_handle(ObjectRef::new(5, 0)),
                )]),
            ),
        ]);
        pdf.replace_object(ObjectRef::new(4, 0), widget).unwrap();
        let default_resources = ObjectHandle::dictionary(vec![(
            b"/Font".to_vec(),
            pdf.get_object_handle(ObjectRef::new(6, 0)),
        )]);

        merge_widget_default_resources_on_page(&mut pdf, ObjectRef::new(3, 0), &default_resources)
            .unwrap();

        let appearance = pdf.get_object_handle(ObjectRef::new(5, 0));
        appearance.try_is_scalar().unwrap();
        let stream_dict = appearance.as_stream_dict().unwrap();
        let resources = stream_dict.try_get_key(b"/Resources").unwrap();
        resources.try_is_scalar().unwrap();
        let fonts = resources.try_get_key(b"/Font").unwrap();
        fonts.try_is_scalar().unwrap();
        let f1 = fonts.try_get_key(b"/F1").unwrap();
        assert_eq!(f1.object_ref(), Some(ObjectRef::new(7, 0)));
    }

    #[test]
    fn qpdf_flatten_skips_default_resources_for_widget_without_acroform_fields() {
        // qpdf's AcroForm analyze returns before the orphan-widget fallback
        // when /AcroForm has no visible /Fields key
        // (QPDFAcroFormDocumentHelper.cc:241-245). Its
        // getFieldForAnnotation therefore returns a null field helper, whose
        // getDefaultResources does not read /AcroForm/DR. A page Widget in
        // this shape must not receive the document default resources.
        let mut pdf = Pdf::open(Cursor::new(build_pdf("/Annots [4 0 R]", &[]))).unwrap();
        pdf.replace_object(ObjectRef::new(7, 0), ObjectHandle::dictionary(Vec::new()))
            .unwrap();
        let font_category = ObjectHandle::dictionary(vec![(
            b"/F1".to_vec(),
            pdf.get_object_handle(ObjectRef::new(7, 0)),
        )]);
        pdf.replace_object(ObjectRef::new(6, 0), font_category)
            .unwrap();
        let appearance = ObjectHandle::direct_stream(
            ObjectHandle::dictionary(vec![(
                b"/Resources".to_vec(),
                ObjectHandle::dictionary(vec![(
                    b"/Font".to_vec(),
                    ObjectHandle::dictionary(Vec::new()),
                )]),
            )]),
            Rc::new(Vec::new()),
        );
        pdf.replace_object(ObjectRef::new(5, 0), appearance)
            .unwrap();
        let widget = ObjectHandle::dictionary(vec![
            (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
            (
                b"/AP".to_vec(),
                ObjectHandle::dictionary(vec![(
                    b"/N".to_vec(),
                    pdf.get_object_handle(ObjectRef::new(5, 0)),
                )]),
            ),
        ]);
        pdf.replace_object(ObjectRef::new(4, 0), widget).unwrap();
        let default_resources = ObjectHandle::dictionary(vec![(
            b"/Font".to_vec(),
            pdf.get_object_handle(ObjectRef::new(6, 0)),
        )]);

        // Keep `/AcroForm/DR` present while omitting `/Fields`, which is the
        // qpdf shape where `analyze()` skips the orphan-widget fallback.
        let catalog = pdf.get_object_handle(ObjectRef::new(1, 0));
        catalog.try_is_scalar().unwrap();
        catalog
            .replace_key(
                b"/AcroForm",
                ObjectHandle::dictionary(vec![(
                    b"/DR".to_vec(),
                    pdf.get_object_handle(ObjectRef::new(6, 0)),
                )]),
            )
            .unwrap();

        merge_widget_default_resources_on_page(&mut pdf, ObjectRef::new(3, 0), &default_resources)
            .unwrap();

        let appearance = pdf.get_object_handle(ObjectRef::new(5, 0));
        appearance.try_is_scalar().unwrap();
        let stream_dict = appearance.as_stream_dict().unwrap();
        let resources = stream_dict.try_get_key(b"/Resources").unwrap();
        resources.try_is_scalar().unwrap();
        let font = resources.try_get_key(b"/Font").unwrap();
        font.try_is_scalar().unwrap();
        assert!(
            font.try_get_keys().unwrap().is_empty(),
            "an unassociated Widget must not inherit /AcroForm/DR"
        );
    }

    #[test]
    fn qpdf_flatten_rejects_a_direct_stream_when_installing_a_missing_resource_category() {
        let mut pdf = Pdf::open(Cursor::new(build_pdf("/Annots [4 0 R]", &[]))).unwrap();
        register_acroform_fields(&mut pdf, &[]);
        let appearance = ObjectHandle::direct_stream(
            ObjectHandle::dictionary(vec![(
                b"/Resources".to_vec(),
                ObjectHandle::dictionary(Vec::new()),
            )]),
            Rc::new(Vec::new()),
        );
        pdf.replace_object(ObjectRef::new(5, 0), appearance)
            .unwrap();
        let widget = ObjectHandle::dictionary(vec![
            (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
            (
                b"/AP".to_vec(),
                ObjectHandle::dictionary(vec![(
                    b"/N".to_vec(),
                    pdf.get_object_handle(ObjectRef::new(5, 0)),
                )]),
            ),
        ]);
        pdf.replace_object(ObjectRef::new(4, 0), widget).unwrap();

        let default_resources = ObjectHandle::dictionary(vec![(
            b"/Font".to_vec(),
            ObjectHandle::direct_stream(ObjectHandle::dictionary(Vec::new()), Rc::new(Vec::new())),
        )]);

        let error = merge_widget_default_resources_on_page(
            &mut pdf,
            ObjectRef::new(3, 0),
            &default_resources,
        )
        .expect_err("qpdf shallowCopy rejects a direct stream resource");
        assert!(matches!(
            error,
            Error::System(message) if message == "stream objects cannot be cloned"
        ));
    }

    #[test]
    fn qpdf_document_flatten_propagates_default_resource_merge_error() {
        let mut pdf = Pdf::open(Cursor::new(build_pdf("/Annots [4 0 R]", &[]))).unwrap();
        let appearance = ObjectHandle::direct_stream(
            ObjectHandle::dictionary(vec![(
                b"/Resources".to_vec(),
                ObjectHandle::dictionary(Vec::new()),
            )]),
            Rc::new(Vec::new()),
        );
        pdf.replace_object(ObjectRef::new(5, 0), appearance)
            .unwrap();
        let widget = ObjectHandle::dictionary(vec![
            (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
            (
                b"/AP".to_vec(),
                ObjectHandle::dictionary(vec![(
                    b"/N".to_vec(),
                    pdf.get_object_handle(ObjectRef::new(5, 0)),
                )]),
            ),
        ]);
        pdf.replace_object(ObjectRef::new(4, 0), widget).unwrap();

        let default_resources = ObjectHandle::dictionary(vec![(
            b"/Font".to_vec(),
            ObjectHandle::direct_stream(ObjectHandle::dictionary(Vec::new()), Rc::new(Vec::new())),
        )]);
        let acroform = ObjectHandle::dictionary(vec![
            (b"/Fields".to_vec(), ObjectHandle::array(Vec::new())),
            (b"/DR".to_vec(), default_resources),
        ]);
        let catalog = pdf.get_object_handle(ObjectRef::new(1, 0));
        catalog.try_is_scalar().unwrap();
        catalog.replace_key(b"/AcroForm", acroform).unwrap();

        let error = flatten_annotations_qpdf(&mut pdf, 0, 0x3)
            .expect_err("production flatten must propagate the DR merge failure");
        assert!(matches!(
            error,
            Error::System(message) if message == "stream objects cannot be cloned"
        ));
    }

    #[test]
    fn qpdf_flatten_privatizes_an_indirect_appearance_resources_before_merging() {
        // qpdf privatizes an indirect appearance /Resources before merging DR
        // in (`QPDFPageDocumentHelper.cc:108-113`): `isIndirect()` triggers a
        // `shallowCopy()` that becomes a fresh direct value on the
        // appearance's own dict, so `mergeResources` -- which mutates its
        // receiver in place -- never writes into an object another
        // appearance (or anything else) might also reference. Two widgets
        // share one indirect /Resources object here; after the merge each
        // appearance must hold its own privatized copy, and the original
        // shared object must be untouched.
        let mut pdf = Pdf::open(Cursor::new(build_pdf("/Annots [4 0 R 6 0 R]", &[]))).unwrap();
        register_acroform_fields(&mut pdf, &[]);
        let shared_font =
            ObjectHandle::dictionary(vec![(b"/F1".to_vec(), ObjectHandle::integer(41))]);
        pdf.replace_object(ObjectRef::new(20, 0), shared_font)
            .unwrap();
        let shared_resources = ObjectHandle::dictionary(vec![(
            b"/Font".to_vec(),
            pdf.get_object_handle(ObjectRef::new(20, 0)),
        )]);
        pdf.replace_object(ObjectRef::new(9, 0), shared_resources)
            .unwrap();

        let appearance1 = ObjectHandle::direct_stream(
            ObjectHandle::dictionary(vec![(
                b"/Resources".to_vec(),
                pdf.get_object_handle(ObjectRef::new(9, 0)),
            )]),
            Rc::new(Vec::new()),
        );
        pdf.replace_object(ObjectRef::new(5, 0), appearance1)
            .unwrap();
        let widget1 = ObjectHandle::dictionary(vec![
            (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
            (
                b"/AP".to_vec(),
                ObjectHandle::dictionary(vec![(
                    b"/N".to_vec(),
                    pdf.get_object_handle(ObjectRef::new(5, 0)),
                )]),
            ),
        ]);
        pdf.replace_object(ObjectRef::new(4, 0), widget1).unwrap();

        let appearance2 = ObjectHandle::direct_stream(
            ObjectHandle::dictionary(vec![(
                b"/Resources".to_vec(),
                pdf.get_object_handle(ObjectRef::new(9, 0)),
            )]),
            Rc::new(Vec::new()),
        );
        pdf.replace_object(ObjectRef::new(7, 0), appearance2)
            .unwrap();
        let widget2 = ObjectHandle::dictionary(vec![
            (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
            (
                b"/AP".to_vec(),
                ObjectHandle::dictionary(vec![(
                    b"/N".to_vec(),
                    pdf.get_object_handle(ObjectRef::new(7, 0)),
                )]),
            ),
        ]);
        pdf.replace_object(ObjectRef::new(6, 0), widget2).unwrap();

        let default_resources = ObjectHandle::dictionary(vec![(
            b"/Font".to_vec(),
            ObjectHandle::dictionary(vec![(b"/Helv".to_vec(), ObjectHandle::integer(42))]),
        )]);

        merge_widget_default_resources_on_page(&mut pdf, ObjectRef::new(3, 0), &default_resources)
            .unwrap();

        let mut privatized_resource_ids = Vec::new();
        for appearance_ref in [ObjectRef::new(5, 0), ObjectRef::new(7, 0)] {
            let appearance = pdf.get_object_handle(appearance_ref);
            appearance.try_is_scalar().unwrap();
            let stream_dict = appearance.as_stream_dict().unwrap();
            let resources = stream_dict.try_get_key(b"/Resources").unwrap();
            assert!(
                resources.object_ref().is_none(),
                "appearance resources must be privatized as a direct copy"
            );
            privatized_resource_ids.push(resources.identity_key());
            resources.try_is_scalar().unwrap();
            let fonts = resources.try_get_key(b"/Font").unwrap();
            fonts.try_is_scalar().unwrap();
            let f1 = fonts.try_get_key(b"/F1").unwrap();
            assert_eq!(f1.peek_as_integer(), Some(41));
            let helv = fonts.try_get_key(b"/Helv").unwrap();
            assert_eq!(helv.peek_as_integer(), Some(42));
        }
        assert!(privatized_resource_ids[0] != privatized_resource_ids[1]);

        let original_resources = pdf.get_object_handle(ObjectRef::new(9, 0));
        original_resources.try_is_scalar().unwrap();
        let original_font = original_resources.try_get_key(b"/Font").unwrap();
        assert_eq!(
            original_font.object_ref(),
            Some(ObjectRef::new(20, 0)),
            "shared resources object must keep its own indirect Font reference, unmerged"
        );
        original_font.try_is_scalar().unwrap();
        let original_f1 = original_font.try_get_key(b"/F1").unwrap();
        assert_eq!(original_f1.peek_as_integer(), Some(41));
        assert_eq!(
            original_font.try_get_keys().unwrap().len(),
            1,
            "shared font dictionary must not gain DR's Helv entry"
        );
    }

    #[test]
    fn qpdf_flatten_ignores_a_malformed_destination_category_absent_from_dr() {
        // qpdf's mergeResources (QPDFObjectHandle.cc:1080) iterates only
        // DR's own categories; a destination-only category is never
        // inspected. The appearance's /Resources here has a malformed
        // indirect /ColorSpace that DR does not have -- if flattening
        // resolved every destination category unconditionally, this
        // malformed value would be touched even though qpdf never would be.
        let mut pdf = Pdf::open(Cursor::new(build_pdf("/Annots [4 0 R]", &[]))).unwrap();
        register_acroform_fields(&mut pdf, &[]);
        let appearance_resources = ObjectHandle::dictionary(vec![
            (b"/Font".to_vec(), ObjectHandle::dictionary(Vec::new())),
            (
                b"/ColorSpace".to_vec(),
                pdf.get_object_handle(ObjectRef::new(8, 0)),
            ),
        ]);
        let appearance = ObjectHandle::direct_stream(
            ObjectHandle::dictionary(vec![(b"/Resources".to_vec(), appearance_resources)]),
            Rc::new(Vec::new()),
        );
        pdf.replace_object(ObjectRef::new(5, 0), appearance)
            .unwrap();
        // Object 8 is never a valid PDF object body -- if this ever gets
        // resolved, the read fails.
        pdf.replace_object(ObjectRef::new(8, 0), ObjectHandle::name(Vec::new()))
            .unwrap();
        let widget = ObjectHandle::dictionary(vec![
            (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
            (
                b"/AP".to_vec(),
                ObjectHandle::dictionary(vec![(
                    b"/N".to_vec(),
                    pdf.get_object_handle(ObjectRef::new(5, 0)),
                )]),
            ),
        ]);
        pdf.replace_object(ObjectRef::new(4, 0), widget).unwrap();

        let default_resources = ObjectHandle::dictionary(vec![(
            b"/Font".to_vec(),
            ObjectHandle::dictionary(Vec::new()),
        )]);

        merge_widget_default_resources_on_page(&mut pdf, ObjectRef::new(3, 0), &default_resources)
            .expect("an unrelated destination-only category must never be touched");

        let appearance = pdf.get_object_handle(ObjectRef::new(5, 0));
        appearance.try_is_scalar().unwrap();
        let stream_dict = appearance.as_stream_dict().unwrap();
        let resources = stream_dict.try_get_key(b"/Resources").unwrap();
        resources.try_is_scalar().unwrap();
        let colorspace = resources.try_get_key(b"/ColorSpace").unwrap();
        assert_eq!(
            colorspace.object_ref(),
            Some(ObjectRef::new(8, 0)),
            "the unrelated malformed category must be left exactly as-is"
        );
    }

    #[test]
    fn qpdf_flatten_appends_an_indirect_scalar_item_from_dr() {
        // qpdf's isScalar() (QPDFObjectHandle.cc:450-453) dereferences
        // before checking, so an indirect scalar item present only in DR's
        // array is recognized as scalar and appended (as its own reference,
        // per unparse()'s indirect-identity-preserving key,
        // QPDFObjectHandle.cc:1575-1583) -- not silently dropped by a
        // non-resolving scalar check that misclassifies it as non-scalar
        // before the `if !is_scalar(&item) { continue; }` gate.
        let mut pdf = Pdf::open(Cursor::new(build_pdf("/Annots [4 0 R]", &[]))).unwrap();
        register_acroform_fields(&mut pdf, &[]);
        let appearance_resources = ObjectHandle::dictionary(vec![(
            b"/ProcSet".to_vec(),
            ObjectHandle::array(vec![ObjectHandle::name(b"PDF".to_vec())]),
        )]);
        let appearance = ObjectHandle::direct_stream(
            ObjectHandle::dictionary(vec![(b"/Resources".to_vec(), appearance_resources)]),
            Rc::new(Vec::new()),
        );
        pdf.replace_object(ObjectRef::new(5, 0), appearance)
            .unwrap();
        let widget = ObjectHandle::dictionary(vec![
            (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
            (
                b"/AP".to_vec(),
                ObjectHandle::dictionary(vec![(
                    b"/N".to_vec(),
                    pdf.get_object_handle(ObjectRef::new(5, 0)),
                )]),
            ),
        ]);
        pdf.replace_object(ObjectRef::new(4, 0), widget).unwrap();

        pdf.replace_object(ObjectRef::new(8, 0), ObjectHandle::name(b"Text".to_vec()))
            .unwrap();
        let default_resources = ObjectHandle::dictionary(vec![(
            b"/ProcSet".to_vec(),
            ObjectHandle::array(vec![pdf.get_object_handle(ObjectRef::new(8, 0))]),
        )]);

        merge_widget_default_resources_on_page(&mut pdf, ObjectRef::new(3, 0), &default_resources)
            .unwrap();

        let appearance = pdf.get_object_handle(ObjectRef::new(5, 0));
        appearance.try_is_scalar().unwrap();
        let stream_dict = appearance.as_stream_dict().unwrap();
        let resources = stream_dict.try_get_key(b"/Resources").unwrap();
        resources.try_is_scalar().unwrap();
        let proc_set = resources.try_get_key(b"/ProcSet").unwrap();
        proc_set.try_is_scalar().unwrap();
        let proc_set_items = proc_set.peek_as_array().unwrap();
        assert_eq!(proc_set_items.len(), 2);
        assert_eq!(proc_set_items[0].peek_as_name(), Some(b"PDF".to_vec()));
        assert_eq!(
            proc_set_items[1].object_ref(),
            Some(ObjectRef::new(8, 0)),
            "DR's indirect scalar item must be appended, not dropped"
        );
    }

    #[test]
    fn qpdf_flatten_keeps_an_indirect_array_category_live_after_merge() {
        // qpdf's array branch (QPDFObjectHandle.cc:1130-1147) mutates a
        // shared indirect destination array in place, unlike its dictionary
        // branch. The shared owner must remain live so the writer observes
        // the merged content.
        let mut pdf = Pdf::open(Cursor::new(build_pdf("/Annots [4 0 R]", &[]))).unwrap();
        register_acroform_fields(&mut pdf, &[]);
        pdf.replace_object(
            ObjectRef::new(9, 0),
            ObjectHandle::array(vec![ObjectHandle::name(b"PDF".to_vec())]),
        )
        .unwrap();
        let appearance_resources = ObjectHandle::dictionary(vec![(
            b"/ProcSet".to_vec(),
            pdf.get_object_handle(ObjectRef::new(9, 0)),
        )]);
        let appearance = ObjectHandle::direct_stream(
            ObjectHandle::dictionary(vec![(b"/Resources".to_vec(), appearance_resources)]),
            Rc::new(Vec::new()),
        );
        pdf.replace_object(ObjectRef::new(5, 0), appearance)
            .unwrap();
        let widget = ObjectHandle::dictionary(vec![
            (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
            (
                b"/AP".to_vec(),
                ObjectHandle::dictionary(vec![(
                    b"/N".to_vec(),
                    pdf.get_object_handle(ObjectRef::new(5, 0)),
                )]),
            ),
        ]);
        pdf.replace_object(ObjectRef::new(4, 0), widget).unwrap();

        let default_resources = ObjectHandle::dictionary(vec![(
            b"/ProcSet".to_vec(),
            ObjectHandle::array(vec![ObjectHandle::name(b"Text".to_vec())]),
        )]);

        merge_widget_default_resources_on_page(&mut pdf, ObjectRef::new(3, 0), &default_resources)
            .unwrap();

        // Reach /ProcSet through the appearance's own resource dictionary,
        // not by looking object 9 up directly, so a regression that rebinds
        // the entry to a different (or direct) array would be caught.
        let appearance = pdf.get_object_handle(ObjectRef::new(5, 0));
        appearance.try_is_scalar().unwrap();
        let stream_dict = appearance.as_stream_dict().unwrap();
        let resources = stream_dict.try_get_key(b"/Resources").unwrap();
        resources.try_is_scalar().unwrap();
        let proc_set = resources.try_get_key(b"/ProcSet").unwrap();
        proc_set.try_is_scalar().unwrap();
        assert_eq!(
            proc_set.object_ref(),
            Some(ObjectRef::new(9, 0)),
            "the merged array must retain its indirect owner identity"
        );
        let proc_set_items = proc_set
            .peek_as_array()
            .expect("shared ProcSet array must remain an array");
        assert_eq!(
            proc_set_items.len(),
            2,
            "the merged array must contain exactly the original and appended items"
        );
        assert_eq!(
            proc_set_items[0].peek_as_name(),
            Some(b"PDF".to_vec()),
            "the existing indirect array item must remain in place"
        );
        assert_eq!(
            proc_set_items[1].peek_as_name(),
            Some(b"Text".to_vec()),
            "the merged indirect array must be reachable through pdf.resolve after the merge"
        );
    }

    #[test]
    fn qpdf_flatten_keeps_an_earlier_indirect_array_merge_after_a_later_category_fails() {
        // merge_resources documents that entries merged before a later
        // category's failure stay installed in the live handle graph,
        // matching an exception unwinding out of qpdf's own loop. DR's
        // categories are visited in key order ("/ProcSet" < "/XObject"),
        // so the indirect /ProcSet array is merged (and mutated) first,
        // then /XObject -- a direct stream, absent from the destination --
        // fails installation via shallow_copy's stream rejection.
        //
        // ObjectHandle reads are always live off the shared canonical
        // handle graph, so a stale-content check alone cannot tell whether
        // the /ProcSet merge survived the later failure -- that is asserted
        // directly through the live handle below.
        let mut pdf = Pdf::open(Cursor::new(build_pdf("/Annots [4 0 R]", &[]))).unwrap();
        register_acroform_fields(&mut pdf, &[]);
        pdf.replace_object(
            ObjectRef::new(9, 0),
            ObjectHandle::array(vec![ObjectHandle::name(b"PDF".to_vec())]),
        )
        .unwrap();
        let appearance_resources = ObjectHandle::dictionary(vec![(
            b"/ProcSet".to_vec(),
            pdf.get_object_handle(ObjectRef::new(9, 0)),
        )]);
        let appearance = ObjectHandle::direct_stream(
            ObjectHandle::dictionary(vec![(b"/Resources".to_vec(), appearance_resources)]),
            Rc::new(Vec::new()),
        );
        pdf.replace_object(ObjectRef::new(5, 0), appearance)
            .unwrap();
        let widget = ObjectHandle::dictionary(vec![
            (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
            (
                b"/AP".to_vec(),
                ObjectHandle::dictionary(vec![(
                    b"/N".to_vec(),
                    pdf.get_object_handle(ObjectRef::new(5, 0)),
                )]),
            ),
        ]);
        pdf.replace_object(ObjectRef::new(4, 0), widget).unwrap();

        let default_resources = ObjectHandle::dictionary(vec![
            (
                b"/ProcSet".to_vec(),
                ObjectHandle::array(vec![ObjectHandle::name(b"Text".to_vec())]),
            ),
            (
                b"/XObject".to_vec(),
                ObjectHandle::direct_stream(
                    ObjectHandle::dictionary(Vec::new()),
                    Rc::new(Vec::new()),
                ),
            ),
        ]);

        // Sanity-check the pre-merge fixture shape.
        let proc_set_before = pdf.get_object_handle(ObjectRef::new(9, 0));
        proc_set_before.try_is_scalar().unwrap();
        let proc_set_before_items = proc_set_before
            .peek_as_array()
            .expect("shared ProcSet array must remain an array");
        assert_eq!(proc_set_before_items.len(), 1);
        assert_eq!(
            proc_set_before_items[0].peek_as_name(),
            Some(b"PDF".to_vec())
        );

        let error = merge_widget_default_resources_on_page(
            &mut pdf,
            ObjectRef::new(3, 0),
            &default_resources,
        )
        .expect_err("the direct-stream /XObject category must still fail after /ProcSet merges");
        assert!(matches!(
            &error,
            Error::System(message) if message == "stream objects cannot be cloned"
        ));

        // qpdf's merge_resources leaves entries merged before a later
        // category failure installed in the live handle graph.

        // Reach /ProcSet through the appearance's own resource dictionary,
        // not by looking object 9 up directly, so a regression that rebinds
        // the entry to a different (or direct) array would be caught.
        let appearance_after = pdf.get_object_handle(ObjectRef::new(5, 0));
        appearance_after.try_is_scalar().unwrap();
        let resources_after = appearance_after.as_stream_dict().unwrap();
        let proc_set_after = resources_after.try_get_key(b"/Resources").unwrap();
        proc_set_after.try_is_scalar().unwrap();
        let proc_set_after = proc_set_after.try_get_key(b"/ProcSet").unwrap();
        proc_set_after.try_is_scalar().unwrap();
        assert_eq!(
            proc_set_after.object_ref(),
            Some(ObjectRef::new(9, 0)),
            "the merged array must retain its indirect owner identity"
        );
        let proc_set_after_items = proc_set_after
            .peek_as_array()
            .expect("shared ProcSet array must remain an array");
        assert_eq!(
            proc_set_after_items.len(),
            2,
            "the merged array must contain exactly the original and appended items"
        );
        assert_eq!(
            proc_set_after_items[0].peek_as_name(),
            Some(b"PDF".to_vec()),
            "the existing ProcSet item must remain after the later failure"
        );
        assert_eq!(
            proc_set_after_items[1].peek_as_name(),
            Some(b"Text".to_vec()),
            "the /ProcSet merge that ran before the /XObject failure must remain \
             installed, not be rolled back"
        );
    }

    #[test]
    fn qpdf_flatten_installs_an_array_default_resource_category_absent_from_the_appearance() {
        // qpdf `replaceKey(rtype, other_val.shallowCopy())`
        // (QPDFObjectHandle.cc:1144-1146): a category absent from the
        // destination is installed wholesale, regardless of its type. Before
        // this fix, an array-shaped `/DR` category such as `/ProcSet` was
        // silently dropped because the merge loop required the source to be
        // a dictionary before even checking whether the destination had the
        // category.
        let mut pdf = Pdf::open(Cursor::new(build_pdf("/Annots [4 0 R]", &[]))).unwrap();
        register_acroform_fields(&mut pdf, &[]);
        // qpdf's `mergeResources` is a no-op unless the appearance stream
        // already has a (possibly empty) `/Resources` dictionary --
        // `getKey("/Resources")` on an absent key returns a null handle, and
        // `mergeResources` returns immediately when the receiver isn't a
        // dictionary (QPDFObjectHandle.cc:1063-1069).
        let appearance = ObjectHandle::direct_stream(
            ObjectHandle::dictionary(vec![(
                b"/Resources".to_vec(),
                ObjectHandle::dictionary(Vec::new()),
            )]),
            Rc::new(Vec::new()),
        );
        pdf.replace_object(ObjectRef::new(5, 0), appearance)
            .unwrap();
        let widget = ObjectHandle::dictionary(vec![
            (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
            (
                b"/AP".to_vec(),
                ObjectHandle::dictionary(vec![(
                    b"/N".to_vec(),
                    pdf.get_object_handle(ObjectRef::new(5, 0)),
                )]),
            ),
        ]);
        pdf.replace_object(ObjectRef::new(4, 0), widget).unwrap();
        let default_resources = ObjectHandle::dictionary(vec![(
            b"/ProcSet".to_vec(),
            ObjectHandle::array(vec![
                ObjectHandle::name(b"PDF".to_vec()),
                ObjectHandle::name(b"Text".to_vec()),
            ]),
        )]);

        merge_widget_default_resources_on_page(&mut pdf, ObjectRef::new(3, 0), &default_resources)
            .unwrap();

        let appearance = pdf.get_object_handle(ObjectRef::new(5, 0));
        appearance.try_is_scalar().unwrap();
        let resources = appearance
            .as_stream_dict()
            .expect("fixture appearance must remain a stream")
            .try_get_key(b"/Resources")
            .expect("fixture appearance must gain a resources dictionary");
        resources.try_is_scalar().unwrap();
        let proc_set = resources
            .try_get_key(b"/ProcSet")
            .expect("fixture appearance must gain ProcSet");
        proc_set.try_is_scalar().unwrap();
        let proc_set_items = proc_set
            .peek_as_array()
            .expect("installed ProcSet category must be an array");
        assert_eq!(
            proc_set_items
                .iter()
                .map(|item| item.peek_as_name())
                .collect::<Vec<_>>(),
            vec![Some(b"PDF".to_vec()), Some(b"Text".to_vec())]
        );
    }

    #[test]
    fn qpdf_flatten_merges_an_array_default_resource_category_deduping_existing_scalars() {
        // qpdf's array branch (QPDFObjectHandle.cc:1130-1147): append only
        // the source scalars the destination doesn't already carry, keeping
        // the destination's own items untouched.
        let mut pdf = Pdf::open(Cursor::new(build_pdf("/Annots [4 0 R]", &[]))).unwrap();
        register_acroform_fields(&mut pdf, &[]);
        let appearance_resources = ObjectHandle::dictionary(vec![(
            b"/ProcSet".to_vec(),
            ObjectHandle::array(vec![ObjectHandle::name(b"PDF".to_vec())]),
        )]);
        let appearance = ObjectHandle::direct_stream(
            ObjectHandle::dictionary(vec![(b"/Resources".to_vec(), appearance_resources)]),
            Rc::new(Vec::new()),
        );
        pdf.replace_object(ObjectRef::new(5, 0), appearance)
            .unwrap();
        let widget = ObjectHandle::dictionary(vec![
            (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
            (
                b"/AP".to_vec(),
                ObjectHandle::dictionary(vec![(
                    b"/N".to_vec(),
                    pdf.get_object_handle(ObjectRef::new(5, 0)),
                )]),
            ),
        ]);
        pdf.replace_object(ObjectRef::new(4, 0), widget).unwrap();
        let default_resources = ObjectHandle::dictionary(vec![(
            b"/ProcSet".to_vec(),
            ObjectHandle::array(vec![
                ObjectHandle::name(b"PDF".to_vec()),
                ObjectHandle::name(b"Text".to_vec()),
            ]),
        )]);

        merge_widget_default_resources_on_page(&mut pdf, ObjectRef::new(3, 0), &default_resources)
            .unwrap();

        let appearance = pdf.get_object_handle(ObjectRef::new(5, 0));
        appearance.try_is_scalar().unwrap();
        let resources = appearance
            .as_stream_dict()
            .expect("fixture appearance must remain a stream")
            .try_get_key(b"/Resources")
            .expect("fixture appearance must retain resources");
        resources.try_is_scalar().unwrap();
        let proc_set = resources
            .try_get_key(b"/ProcSet")
            .expect("fixture appearance must retain ProcSet");
        proc_set.try_is_scalar().unwrap();
        let proc_set_items = proc_set
            .peek_as_array()
            .expect("fixture ProcSet must remain an array");
        assert_eq!(
            proc_set_items
                .iter()
                .map(|item| item.peek_as_name())
                .collect::<Vec<_>>(),
            vec![Some(b"PDF".to_vec()), Some(b"Text".to_vec())],
            "the existing /PDF entry must not duplicate, and /Text must be appended"
        );
    }

    #[test]
    fn qpdf_flatten_leaves_a_type_mismatched_default_resource_category_untouched() {
        // qpdf's `if`/`else if` ladder (QPDFObjectHandle.cc:1083-1147) only
        // mutates `this_val` when both sides are dictionaries or both sides
        // are arrays; any other combination leaves the destination category
        // exactly as it already was.
        let mut pdf = Pdf::open(Cursor::new(build_pdf("/Annots [4 0 R]", &[]))).unwrap();
        register_acroform_fields(&mut pdf, &[]);
        let appearance_resources =
            ObjectHandle::dictionary(vec![(b"/ProcSet".to_vec(), ObjectHandle::integer(7))]);
        let appearance = ObjectHandle::direct_stream(
            ObjectHandle::dictionary(vec![(b"/Resources".to_vec(), appearance_resources)]),
            Rc::new(Vec::new()),
        );
        pdf.replace_object(ObjectRef::new(5, 0), appearance)
            .unwrap();
        let widget = ObjectHandle::dictionary(vec![
            (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
            (
                b"/AP".to_vec(),
                ObjectHandle::dictionary(vec![(
                    b"/N".to_vec(),
                    pdf.get_object_handle(ObjectRef::new(5, 0)),
                )]),
            ),
        ]);
        pdf.replace_object(ObjectRef::new(4, 0), widget).unwrap();
        let default_resources = ObjectHandle::dictionary(vec![(
            b"/ProcSet".to_vec(),
            ObjectHandle::array(vec![ObjectHandle::name(b"PDF".to_vec())]),
        )]);

        merge_widget_default_resources_on_page(&mut pdf, ObjectRef::new(3, 0), &default_resources)
            .unwrap();

        let appearance = pdf.get_object_handle(ObjectRef::new(5, 0));
        appearance.try_is_scalar().unwrap();
        let resources = appearance
            .as_stream_dict()
            .expect("fixture appearance must remain a stream")
            .try_get_key(b"/Resources")
            .expect("fixture appearance must retain resources");
        resources.try_is_scalar().unwrap();
        let proc_set = resources
            .try_get_key(b"/ProcSet")
            .expect("fixture appearance must retain ProcSet");
        proc_set.try_is_scalar().unwrap();
        assert_eq!(proc_set.peek_as_integer(), Some(7));
    }

    #[test]
    fn qpdf_flatten_array_merge_excludes_non_scalar_items() {
        // qpdf's array branch only considers `isScalar()` items for both the
        // dedup set and the append (QPDFObjectHandle.cc:1130-1147); a
        // non-scalar item such as a nested array or dictionary is excluded
        // from the merge entirely, on either side.
        let mut pdf = Pdf::open(Cursor::new(build_pdf("/Annots [4 0 R]", &[]))).unwrap();
        register_acroform_fields(&mut pdf, &[]);
        let appearance_resources = ObjectHandle::dictionary(vec![(
            b"/ProcSet".to_vec(),
            ObjectHandle::array(vec![ObjectHandle::array(vec![ObjectHandle::integer(1)])]),
        )]);
        let appearance = ObjectHandle::direct_stream(
            ObjectHandle::dictionary(vec![(b"/Resources".to_vec(), appearance_resources)]),
            Rc::new(Vec::new()),
        );
        pdf.replace_object(ObjectRef::new(5, 0), appearance)
            .unwrap();
        let widget = ObjectHandle::dictionary(vec![
            (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
            (
                b"/AP".to_vec(),
                ObjectHandle::dictionary(vec![(
                    b"/N".to_vec(),
                    pdf.get_object_handle(ObjectRef::new(5, 0)),
                )]),
            ),
        ]);
        pdf.replace_object(ObjectRef::new(4, 0), widget).unwrap();
        let default_resources = ObjectHandle::dictionary(vec![(
            b"/ProcSet".to_vec(),
            ObjectHandle::array(vec![ObjectHandle::dictionary(Vec::new())]),
        )]);

        merge_widget_default_resources_on_page(&mut pdf, ObjectRef::new(3, 0), &default_resources)
            .unwrap();

        let appearance = pdf.get_object_handle(ObjectRef::new(5, 0));
        appearance.try_is_scalar().unwrap();
        let resources = appearance
            .as_stream_dict()
            .expect("fixture appearance must remain a stream")
            .try_get_key(b"/Resources")
            .expect("fixture appearance must retain resources");
        resources.try_is_scalar().unwrap();
        let proc_set = resources
            .try_get_key(b"/ProcSet")
            .expect("fixture appearance must retain ProcSet");
        proc_set.try_is_scalar().unwrap();
        let proc_set_items = proc_set
            .peek_as_array()
            .expect("fixture ProcSet must remain an array");
        assert_eq!(proc_set_items.len(), 1);
        let nested = proc_set_items[0]
            .peek_as_array()
            .expect("existing ProcSet item must remain a nested array");
        assert_eq!(
            nested[0].peek_as_integer(),
            Some(1),
            "the existing non-scalar item survives; the source's non-scalar item is not appended"
        );
    }

    #[test]
    fn qpdf_flatten_ignores_direct_widget_inline_appearance_for_resource_merge() {
        let mut pdf = Pdf::open(Cursor::new(build_pdf("", &[]))).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let appearance_dict = ObjectHandle::dictionary(vec![
            (b"/Type".to_vec(), ObjectHandle::name(b"XObject".to_vec())),
            (b"/Subtype".to_vec(), ObjectHandle::name(b"Form".to_vec())),
            (
                b"/BBox".to_vec(),
                ObjectHandle::array(vec![
                    ObjectHandle::integer(0),
                    ObjectHandle::integer(0),
                    ObjectHandle::integer(1),
                    ObjectHandle::integer(1),
                ]),
            ),
        ]);
        let appearance = ObjectHandle::dictionary(vec![(
            b"/N".to_vec(),
            ObjectHandle::direct_stream(appearance_dict, Rc::new(Vec::new())),
        )]);
        let widget = ObjectHandle::dictionary(vec![
            (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
            (b"/AP".to_vec(), appearance),
        ]);

        let page = pdf.get_object_handle(page_ref);
        page.try_is_scalar().unwrap();
        page.replace_key(b"/Annots", ObjectHandle::array(vec![widget]))
            .unwrap();

        let default_resources = ObjectHandle::dictionary(Vec::new());
        merge_widget_default_resources_on_page(&mut pdf, page_ref, &default_resources).unwrap();

        let page = pdf.get_object_handle(page_ref);
        page.try_is_scalar().unwrap();
        let annots = page.try_get_key(b"/Annots").unwrap();
        annots.try_is_scalar().unwrap();
        let annots = annots.peek_as_array().unwrap();
        assert_eq!(annots.len(), 1);
    }

    #[test]
    fn qpdf_flatten_ignores_non_stream_appearance_and_malformed_default_resources() {
        let mut pdf = Pdf::open(Cursor::new(build_pdf("/Annots [4 0 R 6 0 R]", &[]))).unwrap();
        register_acroform_fields(&mut pdf, &[]);

        pdf.replace_object(ObjectRef::new(5, 0), ObjectHandle::integer(7))
            .unwrap();
        let non_stream_widget = ObjectHandle::dictionary(vec![
            (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
            (
                b"/AP".to_vec(),
                ObjectHandle::dictionary(vec![(
                    b"/N".to_vec(),
                    pdf.get_object_handle(ObjectRef::new(5, 0)),
                )]),
            ),
        ]);
        pdf.replace_object(ObjectRef::new(4, 0), non_stream_widget)
            .unwrap();

        let stream = ObjectHandle::direct_stream(
            ObjectHandle::dictionary(vec![(
                b"/Resources".to_vec(),
                ObjectHandle::dictionary(Vec::new()),
            )]),
            Rc::new(Vec::new()),
        );
        pdf.replace_object(ObjectRef::new(7, 0), stream).unwrap();
        let malformed_resources_widget = ObjectHandle::dictionary(vec![
            (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
            (
                b"/AP".to_vec(),
                ObjectHandle::dictionary(vec![(
                    b"/N".to_vec(),
                    pdf.get_object_handle(ObjectRef::new(7, 0)),
                )]),
            ),
        ]);
        pdf.replace_object(ObjectRef::new(6, 0), malformed_resources_widget)
            .unwrap();

        let malformed_default_resources = ObjectHandle::integer(11);
        merge_widget_default_resources_on_page(
            &mut pdf,
            ObjectRef::new(3, 0),
            &malformed_default_resources,
        )
        .unwrap();

        assert_eq!(
            pdf.get_object_handle(ObjectRef::new(5, 0))
                .peek_as_integer(),
            Some(7)
        );
        let appearance = pdf.get_object_handle(ObjectRef::new(7, 0));
        appearance.try_is_scalar().unwrap();
        let resources = appearance
            .as_stream_dict()
            .unwrap()
            .try_get_key(b"/Resources")
            .unwrap();
        assert!(resources.peek_as_dictionary().is_some());
        assert!(resources.try_get_keys().unwrap().is_empty());
    }

    #[test]
    fn qpdf_flatten_wraps_content_when_dropping_an_unselected_appearance() {
        let mut pdf = Pdf::open(Cursor::new(build_pdf("/Annots [4 0 R]", &[]))).unwrap();
        let annotation_ref = ObjectRef::new(4, 0);
        pdf.replace_object(annotation_ref, ObjectHandle::dictionary(Vec::new()))
            .unwrap();
        let annotation = pdf.get_object_handle(annotation_ref);
        annotation.try_is_scalar().unwrap();
        annotation
            .replace_key(b"/AP", ObjectHandle::dictionary(Vec::new()))
            .unwrap();

        flatten_annotations_qpdf(&mut pdf, 0, 0x3).unwrap();

        let page = pdf.get_object_handle(ObjectRef::new(3, 0));
        page.try_is_scalar().unwrap();
        assert!(page.try_get_key(b"/Annots").unwrap().peek_is_null());
        let contents = page.try_get_key(b"/Contents").unwrap();
        contents.try_is_scalar().unwrap();
        assert_eq!(contents.peek_as_array().map(|items| items.len()), Some(2));
    }

    #[test]
    fn qpdf_document_flatten_covers_widget_resources_and_removal_paths() {
        let selected_ref = ObjectRef::new(4, 0);
        let unselected_ref = ObjectRef::new(5, 0);
        let link_ref = ObjectRef::new(6, 0);
        let resources_ref = ObjectRef::new(7, 0);
        let font_ref = ObjectRef::new(8, 0);
        let acroform_ref = ObjectRef::new(9, 0);
        let default_resources_ref = ObjectRef::new(10, 0);
        let appearance_ref = ObjectRef::new(12, 0);
        let mut pdf = Pdf::open(Cursor::new(build_pdf(
            "/Rotate 90 /Annots [4 0 R 5 0 R 6 0 R]",
            &[],
        )))
        .unwrap();

        let font_handle = pdf.get_object_handle(font_ref);
        pdf.replace_object(
            resources_ref,
            ObjectHandle::dictionary(vec![(b"/Font".to_vec(), font_handle)]),
        )
        .unwrap();
        pdf.replace_object(font_ref, ObjectHandle::dictionary(Vec::new()))
            .unwrap();
        let appearance = ObjectHandle::direct_stream(
            ObjectHandle::dictionary(vec![
                (
                    b"/BBox".to_vec(),
                    ObjectHandle::array(vec![
                        ObjectHandle::integer(0),
                        ObjectHandle::integer(0),
                        ObjectHandle::integer(100),
                        ObjectHandle::integer(20),
                    ]),
                ),
                (b"/Resources".to_vec(), pdf.get_object_handle(resources_ref)),
            ]),
            Rc::new(Vec::new()),
        );
        pdf.replace_object(appearance_ref, appearance).unwrap();

        let appearance_handle = pdf.get_object_handle(appearance_ref);
        pdf.replace_object(
            selected_ref,
            ObjectHandle::dictionary(vec![
                (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
                (b"/F".to_vec(), ObjectHandle::integer(0x10)),
                (
                    b"/Rect".to_vec(),
                    ObjectHandle::array(vec![
                        ObjectHandle::integer(10),
                        ObjectHandle::integer(20),
                        ObjectHandle::integer(110),
                        ObjectHandle::integer(40),
                    ]),
                ),
                (
                    b"/AP".to_vec(),
                    ObjectHandle::dictionary(vec![(b"/N".to_vec(), appearance_handle)]),
                ),
            ]),
        )
        .unwrap();
        pdf.replace_object(
            unselected_ref,
            ObjectHandle::dictionary(vec![
                (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
                (b"/AP".to_vec(), ObjectHandle::dictionary(Vec::new())),
            ]),
        )
        .unwrap();
        pdf.replace_object(
            link_ref,
            ObjectHandle::dictionary(vec![(
                b"/Subtype".to_vec(),
                ObjectHandle::name(b"Link".to_vec()),
            )]),
        )
        .unwrap();

        pdf.replace_object(
            default_resources_ref,
            ObjectHandle::dictionary(vec![(
                b"/Font".to_vec(),
                ObjectHandle::dictionary(vec![(b"/Helv".to_vec(), ObjectHandle::integer(42))]),
            )]),
        )
        .unwrap();
        let selected_handle = pdf.get_object_handle(selected_ref);
        let default_resources_handle = pdf.get_object_handle(default_resources_ref);
        pdf.replace_object(
            acroform_ref,
            ObjectHandle::dictionary(vec![
                (
                    b"/Fields".to_vec(),
                    ObjectHandle::array(vec![selected_handle]),
                ),
                (b"/DR".to_vec(), default_resources_handle),
            ]),
        )
        .unwrap();
        let root = pdf.get_object_handle(ObjectRef::new(1, 0));
        root.try_is_scalar().unwrap();
        let acroform_handle = pdf.get_object_handle(acroform_ref);
        root.replace_key(b"/AcroForm", acroform_handle).unwrap();

        flatten_annotations_qpdf(&mut pdf, 0, 0x3).unwrap();
        let appearance = pdf.get_object_handle(appearance_ref);
        appearance.try_is_scalar().unwrap();
        let stream_dict = appearance
            .as_stream_dict()
            .expect("fixture appearance must remain a stream");
        let resources = stream_dict
            .try_get_key(b"/Resources")
            .expect("appearance must retain resources");
        assert!(
            resources.is_direct(),
            "flattening must privatize /Resources into a direct copy, not keep the shared {resources_ref:?} indirect reference"
        );
        resources.try_is_scalar().unwrap();
        let fonts = resources
            .try_get_key(b"/Font")
            .expect("appearance must retain Font resources");
        assert!(
            fonts.is_direct(),
            "flattening must privatize /Font into a direct copy, not keep the shared {font_ref:?} indirect reference"
        );
        fonts.try_is_scalar().unwrap();
        let helv = fonts.try_get_key(b"/Helv").unwrap();
        helv.try_is_scalar().unwrap();
        assert_eq!(helv.peek_as_integer(), Some(42));

        let page = pdf.get_object_handle(ObjectRef::new(3, 0));
        page.try_is_scalar().unwrap();
        let annots = page.try_get_key(b"/Annots").unwrap();
        annots.try_is_scalar().unwrap();
        let annots = annots.peek_as_array().expect("retained annotations array");
        assert_eq!(annots.len(), 1);
        assert_eq!(annots[0].object_ref(), Some(link_ref));
        let contents = page.try_get_key(b"/Contents").unwrap();
        contents.try_is_scalar().unwrap();
        assert!(contents.peek_as_array().is_some());

        let root = pdf.get_object_handle(ObjectRef::new(1, 0));
        root.try_is_scalar().unwrap();
        assert!(
            !root
                .peek_as_dictionary()
                .expect("fixture root must remain a dictionary")
                .contains_key(b"/AcroForm".as_slice()),
            "/AcroForm must be removed as a dictionary entry, not merely nulled -- \
             try_get_key alone cannot distinguish an absent key from a present null \
             value, matching qpdf's own key/null conflation"
        );
    }

    // -----------------------------------------------------------------------
    // Minimal PDF builder
    // -----------------------------------------------------------------------

    /// Build a minimal PDF byte vector.
    ///
    /// `page_extra` is appended to the page dict (e.g. `/Annots [4 0 R]`).
    /// `extra_objects` is `(object_number, raw_bytes)`.
    fn build_pdf(page_extra: &str, extra_objects: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let mut pdf = Vec::new();
        pdf.extend_from_slice(b"%PDF-1.4\n");

        let off1 = pdf.len() as u64;
        pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

        let off2 = pdf.len() as u64;
        pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");

        let off3 = pdf.len() as u64;
        let page_body = format!(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] {page_extra} >>\nendobj\n"
        );
        pdf.extend_from_slice(page_body.as_bytes());

        let mut extra_offsets: Vec<(u32, u64)> = Vec::new();
        for &(num, ref body) in extra_objects.iter() {
            let off = pdf.len() as u64;
            extra_offsets.push((num, off));
            pdf.extend_from_slice(body);
        }

        let xref_start = pdf.len() as u64;
        let max_num = extra_offsets.iter().map(|(n, _)| *n).max().unwrap_or(3);
        let total = max_num as usize + 1;
        let mut xref = format!("xref\n0 {total}\n0000000000 65535 f \n");
        xref.push_str(&format!("{:010} 00000 n \n", off1));
        xref.push_str(&format!("{:010} 00000 n \n", off2));
        xref.push_str(&format!("{:010} 00000 n \n", off3));
        for i in 4u32..=max_num {
            if let Some((_, off)) = extra_offsets.iter().find(|(n, _)| *n == i) {
                xref.push_str(&format!("{:010} 00000 n \n", off));
            } else {
                xref.push_str("0000000000 65535 f \n");
            }
        }
        pdf.extend_from_slice(xref.as_bytes());
        let trailer =
            format!("trailer\n<< /Size {total} /Root 1 0 R >>\nstartxref\n{xref_start}\n%%EOF\n");
        pdf.extend_from_slice(trailer.as_bytes());
        pdf
    }

    /// Register `widget_refs` in `/AcroForm/Fields` so qpdf's
    /// `AcroFormDocumentHelper::analyze` associates them with a field (the
    /// precondition `merge_widget_default_resources_on_page` now requires
    /// before merging `/AcroForm/DR`). Uses a synthetic high object number
    /// for the `/AcroForm` dict so it never collides with a fixture's own
    /// numbering.
    fn register_acroform_fields<R: Read + Seek>(pdf: &mut Pdf<R>, widget_refs: &[ObjectRef]) {
        let field_handles = widget_refs
            .iter()
            .copied()
            .map(|widget_ref| pdf.get_object_handle(widget_ref))
            .collect();
        let acroform_ref = ObjectRef::new(900, 0);
        pdf.replace_object(
            acroform_ref,
            ObjectHandle::dictionary(vec![(
                b"/Fields".to_vec(),
                ObjectHandle::array(field_handles),
            )]),
        )
        .unwrap();

        let root = pdf.get_object_handle(ObjectRef::new(1, 0));
        root.try_is_scalar().unwrap();
        root.replace_key(b"/Type", ObjectHandle::name(b"Catalog".to_vec()))
            .unwrap();
        root.replace_key(b"/Pages", pdf.get_object_handle(ObjectRef::new(2, 0)))
            .unwrap();
        root.replace_key(b"/AcroForm", pdf.get_object_handle(acroform_ref))
            .unwrap();
    }

    /// Build a minimal Form XObject stream with given /BBox.
    fn make_xobj_stream(bbox: [f64; 4], content: &[u8]) -> Vec<u8> {
        let inner = format!(
            "<< /Type /XObject /Subtype /Form /BBox [{} {} {} {}] /Length {} >>",
            bbox[0],
            bbox[1],
            bbox[2],
            bbox[3],
            content.len()
        );
        let mut out = inner.into_bytes();
        out.extend_from_slice(b"\nstream\n");
        out.extend_from_slice(content);
        out.extend_from_slice(b"\nendstream\n");
        out
    }

    /// Build a Form XObject candidate without `/Subtype` so flattening must
    /// install qpdf's required `/Subtype /Form` mutation.
    fn make_xobj_stream_without_subtype(bbox: [f64; 4], content: &[u8]) -> Vec<u8> {
        let inner = format!(
            "<< /Type /XObject /BBox [{} {} {} {}] /Length {} >>",
            bbox[0],
            bbox[1],
            bbox[2],
            bbox[3],
            content.len()
        );
        let mut out = inner.into_bytes();
        out.extend_from_slice(b"\nstream\n");
        out.extend_from_slice(content);
        out.extend_from_slice(b"\nendstream\n");
        out
    }

    /// Wrap raw stream bytes with object header/footer.
    fn obj_wrap(num: u32, body: Vec<u8>) -> (u32, Vec<u8>) {
        let header = format!("{num} 0 obj\n").into_bytes();
        let footer = b"endobj\n".to_vec();
        let mut out = header;
        out.extend_from_slice(&body);
        out.extend_from_slice(&footer);
        (num, out)
    }

    /// Wrap a dictionary string as an indirect object.
    fn obj_dict(num: u32, dict: &str) -> (u32, Vec<u8>) {
        let body = format!("{dict}\n").into_bytes();
        obj_wrap(num, body)
    }

    /// Build a minimal annotation fixture for direct ObjectHandle placement
    /// tests. `stream_dictionary` is already a complete stream dictionary and
    /// is wrapped as object 5 when present.
    fn open_annotation_object_helper_fixture(
        annotation: &str,
        stream_dictionary: Option<&str>,
    ) -> Pdf<Cursor<Vec<u8>>> {
        let mut objects = vec![obj_dict(4, annotation)];
        if let Some(stream_dictionary) = stream_dictionary {
            let mut stream = stream_dictionary.as_bytes().to_vec();
            stream.extend_from_slice(b"\nstream\n\nendstream\n");
            objects.push(obj_wrap(5, stream));
        }
        Pdf::open(Cursor::new(build_pdf("", &objects))).unwrap()
    }

    #[test]
    fn annotation_object_helper_qpdf_validation_and_rotation_paths() {
        let stream_dictionary = "<< /Type /XObject /Subtype /Form /BBox [0 0 100 20] /Length 0 >>";
        let annotation = "<< /Type /Annot /Rect [10 20 110 40] /F 4 /AP << /N 5 0 R >> >>";

        let mut pdf =
            open_annotation_object_helper_fixture("<< /Type /Annot /Rect [0 0 100 20] >>", None);
        assert!(
            AnnotationObjectHelper::new(pdf.get_object_handle(ObjectRef::new(4, 0)))
                .get_page_content_for_appearance_with_flags("/Fxo1", 0, 0, 0)
                .unwrap()
                .is_empty()
        );

        let mut pdf = open_annotation_object_helper_fixture(annotation, Some(stream_dictionary));
        assert!(
            AnnotationObjectHelper::new(pdf.get_object_handle(ObjectRef::new(4, 0)))
                .get_page_content_for_appearance_with_flags("/Fxo1", 0, 0, 4)
                .unwrap()
                .is_empty()
        );

        let mut pdf = open_annotation_object_helper_fixture(
            "<< /Type /Annot /Rect [0 0 100] /AP << /N 5 0 R >> >>",
            Some(stream_dictionary),
        );
        assert!(
            AnnotationObjectHelper::new(pdf.get_object_handle(ObjectRef::new(4, 0)))
                .get_page_content_for_appearance_with_flags("/Fxo1", 0, 0, 0)
                .unwrap()
                .is_empty()
        );

        let mut pdf = open_annotation_object_helper_fixture(
            "<< /Type /Annot /Rect [0 0 bad 20] /AP << /N 5 0 R >> >>",
            Some(stream_dictionary),
        );
        assert!(
            AnnotationObjectHelper::new(pdf.get_object_handle(ObjectRef::new(4, 0)))
                .get_page_content_for_appearance_with_flags("/Fxo1", 0, 0, 0)
                .unwrap()
                .is_empty()
        );

        let mut pdf = open_annotation_object_helper_fixture(
            annotation,
            Some(
                "<< /Type /XObject /Subtype /Form /BBox [0 0 100 20] /Matrix [1 0 0] /Length 0 >>",
            ),
        );
        assert!(
            !AnnotationObjectHelper::new(pdf.get_object_handle(ObjectRef::new(4, 0)))
                .get_page_content_for_appearance_with_flags("/Fxo1", 0, 0, 0)
                .unwrap()
                .is_empty()
        );

        let mut pdf = open_annotation_object_helper_fixture(
            annotation,
            Some(
                "<< /Type /XObject /Subtype /Form /BBox [0 0 100 20] /Matrix [1 0 bad 1 0 0] /Length 0 >>",
            ),
        );
        assert!(
            !AnnotationObjectHelper::new(pdf.get_object_handle(ObjectRef::new(4, 0)))
                .get_page_content_for_appearance_with_flags("/Fxo1", 0, 0, 0)
                .unwrap()
                .is_empty()
        );

        for rotate in [180, 270, 45] {
            let annotation = "<< /Type /Annot /Rect [10 20 110 40] /F 16 /AP << /N 5 0 R >> >>";
            let mut pdf =
                open_annotation_object_helper_fixture(annotation, Some(stream_dictionary));
            assert!(
                !AnnotationObjectHelper::new(pdf.get_object_handle(ObjectRef::new(4, 0)))
                    .get_page_content_for_appearance_with_flags("/Fxo1", rotate, 0, 0)
                    .unwrap()
                    .is_empty(),
                "qpdf NoRotate path must produce content for rotation {rotate}"
            );
        }
    }

    #[test]
    fn flatten_annotations_uses_canonical_inline_appearance() {
        let mut pdf = Pdf::open(Cursor::new(build_pdf("/Annots [4 0 R]", &[]))).unwrap();
        let annotation_ref = ObjectRef::new(4, 0);
        pdf.replace_object(annotation_ref, ObjectHandle::dictionary(Vec::new()))
            .unwrap();
        let annotation = pdf.get_object_handle(annotation_ref);
        annotation.try_is_scalar().unwrap();
        annotation
            .replace_key(b"/Subtype", ObjectHandle::name(b"Widget".to_vec()))
            .unwrap();
        annotation
            .replace_key(
                b"/Rect",
                ObjectHandle::array(vec![
                    ObjectHandle::integer(0),
                    ObjectHandle::integer(0),
                    ObjectHandle::integer(100),
                    ObjectHandle::integer(20),
                ]),
            )
            .unwrap();
        annotation
            .replace_key(
                b"/AP",
                ObjectHandle::dictionary(vec![(
                    b"/N".to_vec(),
                    ObjectHandle::direct_stream(
                        ObjectHandle::dictionary(vec![(
                            b"/BBox".to_vec(),
                            ObjectHandle::array(vec![
                                ObjectHandle::integer(0),
                                ObjectHandle::integer(0),
                                ObjectHandle::integer(100),
                                ObjectHandle::integer(20),
                            ]),
                        )]),
                        Rc::new(Vec::new()),
                    ),
                )]),
            )
            .unwrap();

        assert_eq!(
            flatten_annotations_on_page(&mut pdf, ObjectRef::new(3, 0), FlattenMode::All).unwrap(),
            1
        );
        assert!(page_content_bytes(&mut pdf, ObjectRef::new(3, 0))
            .unwrap()
            .windows(2)
            .any(|window| window == b"Do"));
    }

    #[test]
    fn flatten_annotations_uses_canonical_indirect_appearance_dictionary() {
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n4, obj4_bytes) = obj_dict(4, "<< /Type /Annot /Rect [0 0 100 20] /AP 5 0 R >>");
        let (n5, obj5_bytes) = obj_dict(5, "<< /N 6 0 R >>");
        let (n6, obj6_bytes) = obj_wrap(6, xobj_body);
        let bytes = build_pdf(
            "/Annots [4 0 R]",
            &[(n4, obj4_bytes), (n5, obj5_bytes), (n6, obj6_bytes)],
        );
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();

        assert_eq!(
            flatten_annotations_on_page(&mut pdf, ObjectRef::new(3, 0), FlattenMode::All).unwrap(),
            1
        );
        assert!(page_content_bytes(&mut pdf, ObjectRef::new(3, 0))
            .unwrap()
            .windows(2)
            .any(|window| window == b"Do"));
    }

    #[test]
    fn flatten_annotations_preserves_direct_annotation_handle_until_removal() {
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let bytes = build_pdf(
            "/Annots [<< /Type /Annot /Subtype /Link /Rect [0 0 100 20] /AP << /N 5 0 R >> >>]",
            &[obj_wrap(5, xobj_body)],
        );
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();

        assert_eq!(
            flatten_annotations_on_page(&mut pdf, ObjectRef::new(3, 0), FlattenMode::All).unwrap(),
            1
        );
        let annotations = {
            let mut page_helper = page_helper_for_ref(&mut pdf, ObjectRef::new(3, 0));
            page_helper
                .get_annotation_handles(None)
                .expect("annotation list should be readable after flattening")
        };
        assert!(annotations.is_empty());
        let page = pdf.get_object_handle(ObjectRef::new(3, 0));
        page.try_is_scalar().unwrap();
        assert!(!page.try_has_key(b"/Annots").unwrap());
        assert!(page_content_bytes(&mut pdf, ObjectRef::new(3, 0))
            .unwrap()
            .windows(2)
            .any(|window| window == b"Do"));
    }

    #[test]
    fn flatten_widget_all_mode() {
        // obj 4 = annotation with /AP/N pointing to obj 5 (a Form XObject)
        // obj 5 = Form XObject stream /BBox [0 0 100 20]
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"0.5 g 0 0 100 20 re f");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body);

        // Annotation with /AP/N referencing obj 5, /Rect [50 50 150 70]
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [50 50 150 70] /AP << /N 5 0 R >> >>",
        );

        let bytes = build_pdf("/Annots [4 0 R]", &[(n4, obj4_bytes), (n5, obj5_bytes)]);
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();
        assert_eq!(count, 1);

        // Page /Resources/XObject should have one entry pointing to the xobj.
        let page = pdf.get_object_handle(page_ref);
        page.try_is_scalar().unwrap();
        let resources = page.try_get_key(b"/Resources").unwrap();
        resources.try_is_scalar().unwrap();
        let xobj = resources.try_get_key(b"/XObject").unwrap();
        xobj.try_is_scalar().unwrap();
        let xobj_dict = xobj.peek_as_dictionary().expect("XObject should be a dict");
        assert_eq!(xobj_dict.len(), 1, "exactly one XObject entry");
        // The value should reference obj 5.
        let xobj_val = xobj_dict.values().next().unwrap();
        assert_eq!(
            xobj_val.object_ref(),
            Some(ObjectRef::new(5, 0)),
            "XObject should reference the source Form XObject"
        );

        // Page content should contain "cm" and "Do".
        let content = page_content_bytes(&mut pdf, page_ref).unwrap();
        let content_str = String::from_utf8_lossy(&content);
        assert!(content_str.contains("cm"), "content should contain cm");
        assert!(content_str.contains("Do"), "content should contain Do");
        assert!(content_str.contains('q'), "content should contain q");
        assert!(content_str.contains('Q'), "content should contain Q");

        // qpdf removes /Annots after every annotation has been flattened.
        assert!(!page.try_has_key(b"/Annots").unwrap());
    }

    // -----------------------------------------------------------------------
    // Test: placement matrix values
    // -----------------------------------------------------------------------
    #[test]
    fn placement_matrix_values() {
        // BBox [0 0 100 20] identity matrix, Rect [50 50 150 70]
        // sx = (150-50)/(100-0) = 1.0, sy = (70-50)/(20-0) = 1.0
        // A = [1 0 0 1 50 50]
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body);
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [50 50 150 70] /AP << /N 5 0 R >> >>",
        );

        let bytes = build_pdf("/Annots [4 0 R]", &[(n4, obj4_bytes), (n5, obj5_bytes)]);
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();

        let content = page_content_bytes(&mut pdf, page_ref).unwrap();
        let content_str = String::from_utf8_lossy(&content);

        // Matrix should be "1 0 0 1 50 50 cm"
        assert!(
            content_str.contains("1 0 0 1 50 50 cm"),
            "expected identity+translate matrix, got: {content_str}"
        );
    }

    // -----------------------------------------------------------------------
    // Test: Print mode — only annotations with Print bit
    // -----------------------------------------------------------------------
    #[test]
    fn print_mode_only_prints_print_bit_annotations() {
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body.clone());
        let (n6, obj6_bytes) = obj_wrap(6, xobj_body);

        // obj 4: Print bit set (0x04)
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [0 0 100 20] /F 4 /AP << /N 5 0 R >> >>",
        );
        // obj 7: No Print bit (F=0)
        let (n7, obj7_bytes) = obj_dict(
            7,
            "<< /Type /Annot /Subtype /Widget /Rect [100 0 200 20] /F 0 /AP << /N 6 0 R >> >>",
        );

        let bytes = build_pdf(
            "/Annots [4 0 R 7 0 R]",
            &[
                (n4, obj4_bytes),
                (n5, obj5_bytes),
                (n6, obj6_bytes),
                (n7, obj7_bytes),
            ],
        );
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::Print).unwrap();
        assert_eq!(
            count, 1,
            "only the Print-bit annotation should be flattened"
        );

        // The non-Print annotation (obj 7) should still be in /Annots.
        let annotations = {
            let mut page_helper = page_helper_for_ref(&mut pdf, page_ref);
            page_helper
                .get_annotation_handles(None)
                .expect("remaining annotation list should be readable")
        };
        assert_eq!(annotations.len(), 1, "one annotation should remain");
        assert_eq!(
            annotations[0].object_ref(),
            Some(ObjectRef::new(7, 0)),
            "the non-Print annotation should remain"
        );
    }

    // -----------------------------------------------------------------------
    // Test: Screen mode — only annotations without Print bit
    // -----------------------------------------------------------------------
    #[test]
    fn screen_mode_only_flattens_non_print_annotations() {
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body.clone());
        let (n6, obj6_bytes) = obj_wrap(6, xobj_body);

        // obj 4: Print bit set
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [0 0 100 20] /F 4 /AP << /N 5 0 R >> >>",
        );
        // obj 7: No Print bit (screen annotation)
        let (n7, obj7_bytes) = obj_dict(
            7,
            "<< /Type /Annot /Subtype /Widget /Rect [100 0 200 20] /F 0 /AP << /N 6 0 R >> >>",
        );

        let bytes = build_pdf(
            "/Annots [4 0 R 7 0 R]",
            &[
                (n4, obj4_bytes),
                (n5, obj5_bytes),
                (n6, obj6_bytes),
                (n7, obj7_bytes),
            ],
        );
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::Screen).unwrap();
        assert_eq!(count, 1, "only the no-Print annotation should be flattened");

        // The Print annotation (obj 4) should still be in /Annots.
        let annotations = {
            let mut page_helper = page_helper_for_ref(&mut pdf, page_ref);
            page_helper
                .get_annotation_handles(None)
                .expect("remaining annotation list should be readable")
        };
        assert_eq!(annotations.len(), 1);
        assert_eq!(
            annotations[0].object_ref(),
            Some(ObjectRef::new(4, 0)),
            "the Print annotation should remain"
        );
    }

    // -----------------------------------------------------------------------
    // Test: Hidden annotation is skipped in All mode
    // -----------------------------------------------------------------------
    #[test]
    fn hidden_annotation_skipped_in_all_mode() {
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body);
        // Hidden bit = 0x2
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [0 0 100 20] /F 2 /AP << /N 5 0 R >> >>",
        );

        let bytes = build_pdf("/Annots [4 0 R]", &[(n4, obj4_bytes), (n5, obj5_bytes)]);
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();
        assert_eq!(count, 0, "hidden annotation should be skipped");
    }

    // -----------------------------------------------------------------------
    // Test: annotation without /AP is skipped (no error)
    // -----------------------------------------------------------------------
    #[test]
    fn annotation_without_ap_is_skipped() {
        let (n4, obj4_bytes) =
            obj_dict(4, "<< /Type /Annot /Subtype /Widget /Rect [0 0 100 20] >>");

        let bytes = build_pdf("/Annots [4 0 R]", &[(n4, obj4_bytes)]);
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();
        assert_eq!(count, 0);
    }

    // -----------------------------------------------------------------------
    // Test: checkbox state dict (/AP/N is a sub-dict with /AS selection)
    // -----------------------------------------------------------------------
    #[test]
    fn checkbox_state_dict_with_as_selection() {
        // obj 5 = Form XObject for /On state
        let xobj_on = make_xobj_stream([0.0, 0.0, 20.0, 20.0], b"1 g 0 0 20 20 re f");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_on);

        // obj 4 = checkbox annotation with /AP/N as state dict, /AS /On
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [10 10 30 30] \
             /AS /On /AP << /N << /On 5 0 R /Off 0 0 R >> >> >>",
        );

        let bytes = build_pdf("/Annots [4 0 R]", &[(n4, obj4_bytes), (n5, obj5_bytes)]);
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();
        assert_eq!(count, 1, "checkbox On state should be flattened");

        let content = page_content_bytes(&mut pdf, page_ref).unwrap();
        let content_str = String::from_utf8_lossy(&content);
        assert!(content_str.contains("Do"), "content should contain Do");
    }

    // -----------------------------------------------------------------------
    // Test: qpdf writer round-trip — output is valid parseable PDF
    // -----------------------------------------------------------------------
    #[test]
    fn pdf_writer_round_trip_is_valid() {
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"0.5 g 0 0 100 20 re f");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body);
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [50 50 150 70] /AP << /N 5 0 R >> >>",
        );

        let bytes = build_pdf("/Annots [4 0 R]", &[(n4, obj4_bytes), (n5, obj5_bytes)]);
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();

        // Write and re-open the PDF.
        let out = write_qpdf_to_memory(&mut pdf, |_| {}).unwrap();

        let mut pdf2 = Pdf::open(Cursor::new(out)).unwrap();
        let pages = page_refs(&mut pdf2).unwrap();
        assert_eq!(pages.len(), 1);

        // Content must contain Do.
        let content = page_content_bytes(&mut pdf2, pages[0]).unwrap();
        assert!(content.windows(2).any(|w| w == b"Do"));
    }

    #[test]
    fn flatten_annotations_writes_form_subtype_for_indirect_appearance() {
        let xobj_body =
            make_xobj_stream_without_subtype([0.0, 0.0, 100.0, 20.0], b"0.5 g 0 0 100 20 re f");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body);
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [50 50 150 70] /AP << /N 5 0 R >> >>",
        );

        let bytes = build_pdf("/Annots [4 0 R]", &[(n4, obj4_bytes), (n5, obj5_bytes)]);
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);
        let appearance = pdf.get_object_handle(ObjectRef::new(5, 0));
        appearance.try_is_scalar().unwrap();
        assert!(!appearance
            .as_stream_dict()
            .expect("fixture appearance must be a stream")
            .try_has_key(b"/Subtype")
            .unwrap());

        assert_eq!(
            flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap(),
            1
        );

        let out = write_qpdf_to_memory(&mut pdf, |_| {}).unwrap();
        let mut pdf2 = Pdf::open(Cursor::new(out)).unwrap();
        // Follow the renumbered appearance through the reopened page's
        // /Resources/XObject entry instead of a hard-coded object number: the
        // canonical writer renumbers every emitted object in breadth-first
        // traversal order (`writer/rewrite_renumber.rs`), so the appearance's
        // output object number is incidental to the current page graph.
        let written_page_ref = crate::pages::page_refs(&mut pdf2).unwrap()[0];
        let written_page = pdf2.get_object_handle(written_page_ref);
        written_page.try_is_scalar().unwrap();
        let resources = written_page.try_get_key(b"/Resources").unwrap();
        resources.try_is_scalar().unwrap();
        let xobjects = resources.try_get_key(b"/XObject").unwrap();
        xobjects.try_is_scalar().unwrap();
        let xobject_entries = xobjects
            .peek_as_dictionary()
            .expect("flattened page must expose an /XObject dictionary");
        assert_eq!(
            xobject_entries.len(),
            1,
            "the flattened appearance should be the page's only XObject"
        );
        let appearance = xobject_entries.into_values().next().unwrap();
        appearance.try_is_scalar().unwrap();
        let appearance_dict = appearance
            .as_stream_dict()
            .expect("written appearance must remain a stream");
        let subtype = appearance_dict
            .try_get_key(b"/Subtype")
            .expect("flattening must write /Subtype");
        subtype.try_is_scalar().unwrap();
        assert_eq!(subtype.peek_as_name(), Some(b"Form".to_vec()));
    }

    // -----------------------------------------------------------------------
    // Test: non-identity /Matrix in the Form XObject
    // -----------------------------------------------------------------------
    #[test]
    fn non_identity_matrix_in_xobj() {
        // /Matrix [2 0 0 2 0 0] scales BBox [0 0 50 10] → transformed bbox [0 0 100 20]
        // Rect [50 50 150 70]: rx_width=100, ry_height=20
        // tx_width=100, ty_height=20 → sx=1.0, sy=1.0
        // A = [1 0 0 1 50 50]
        let xobj_str =
            "<< /Type /XObject /Subtype /Form /BBox [0 0 50 10] /Matrix [2 0 0 2 0 0] /Length 0 >>\nstream\n\nendstream\n";
        let (n5, obj5_bytes) = obj_wrap(5, xobj_str.as_bytes().to_vec());
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [50 50 150 70] /AP << /N 5 0 R >> >>",
        );

        let bytes = build_pdf("/Annots [4 0 R]", &[(n4, obj4_bytes), (n5, obj5_bytes)]);
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();

        let content = page_content_bytes(&mut pdf, page_ref).unwrap();
        let content_str = String::from_utf8_lossy(&content);
        // transformed bbox is [0 0 100 20], rx0=50 ry0=50
        // sx=100/100=1, sy=20/20=1, e=50-1*0=50, f=50-1*0=50
        assert!(
            content_str.contains("1 0 0 1 50 50 cm"),
            "expected A=[1 0 0 1 50 50], got: {content_str}"
        );
    }

    // -----------------------------------------------------------------------
    // Test: return count is correct for multiple annotations
    // -----------------------------------------------------------------------
    #[test]
    fn multiple_annotations_flattened_count() {
        let xobj_body1 = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let xobj_body2 = make_xobj_stream([0.0, 0.0, 50.0, 50.0], b"");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body1);
        let (n6, obj6_bytes) = obj_wrap(6, xobj_body2);
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [0 0 100 20] /AP << /N 5 0 R >> >>",
        );
        let (n7, obj7_bytes) = obj_dict(
            7,
            "<< /Type /Annot /Subtype /Widget /Rect [100 100 150 150] /AP << /N 6 0 R >> >>",
        );

        let bytes = build_pdf(
            "/Annots [4 0 R 7 0 R]",
            &[
                (n4, obj4_bytes),
                (n5, obj5_bytes),
                (n6, obj6_bytes),
                (n7, obj7_bytes),
            ],
        );
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();
        assert_eq!(count, 2);

        // Both XObjects in /Resources.
        let page = pdf.get_object_handle(page_ref);
        page.try_is_scalar().unwrap();
        let resources = page.try_get_key(b"/Resources").unwrap();
        resources.try_is_scalar().unwrap();
        let xobj_dict = resources.try_get_key(b"/XObject").unwrap();
        xobj_dict.try_is_scalar().unwrap();
        assert_eq!(
            xobj_dict.peek_as_dictionary().unwrap().len(),
            2,
            "two XObject entries"
        );

        // qpdf removes /Annots after every annotation has been flattened.
        // try_get_key alone cannot distinguish an absent key from a present
        // null value (qpdf's own key/null conflation), so check the raw
        // dictionary entries instead of relying on is_null().
        assert!(
            !page
                .peek_as_dictionary()
                .expect("fixture page must remain a dictionary")
                .contains_key(b"/Annots".as_slice()),
            "/Annots must be removed as a dictionary entry, not merely nulled"
        );
    }

    // -----------------------------------------------------------------------
    // Test: flatten_annotations (document-level)
    // -----------------------------------------------------------------------
    #[test]
    fn flatten_annotations_document_level() {
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body);
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [50 50 150 70] /AP << /N 5 0 R >> >>",
        );

        let bytes = build_pdf("/Annots [4 0 R]", &[(n4, obj4_bytes), (n5, obj5_bytes)]);
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();

        let count = flatten_annotations(&mut pdf, FlattenMode::All).unwrap();
        assert_eq!(count, 1);
    }

    // -----------------------------------------------------------------------
    // Test: annotation with no /Rect is skipped (line 125)
    // -----------------------------------------------------------------------
    #[test]
    fn annotation_without_rect_is_skipped() {
        // Build annotation with /AP but no /Rect
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body);
        let (n4, obj4_bytes) =
            obj_dict(4, "<< /Type /Annot /Subtype /Widget /AP << /N 5 0 R >> >>");

        let bytes = build_pdf("/Annots [4 0 R]", &[(n4, obj4_bytes), (n5, obj5_bytes)]);
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();
        assert_eq!(count, 0, "annotation without /Rect should be skipped");
    }

    // -----------------------------------------------------------------------
    // Test: inverted /Rect (llx>urx, lly>ury) is normalized (lines 132,137)
    // -----------------------------------------------------------------------
    #[test]
    fn inverted_rect_normalized_and_flattened() {
        // /Rect [150 70 50 50] → swapped to [50 50 150 70]
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body);
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [150 70 50 50] /AP << /N 5 0 R >> >>",
        );

        let bytes = build_pdf("/Annots [4 0 R]", &[(n4, obj4_bytes), (n5, obj5_bytes)]);
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();
        assert_eq!(count, 1, "inverted rect should be normalized and flattened");

        let content = page_content_bytes(&mut pdf, page_ref).unwrap();
        let content_str = String::from_utf8_lossy(&content);
        assert!(content_str.contains("cm"), "content should contain cm");
    }

    // -----------------------------------------------------------------------
    // Test: degenerate /Rect (zero-dimension) is skipped (line 142)
    // -----------------------------------------------------------------------
    #[test]
    fn degenerate_zero_dim_rect_is_skipped() {
        // /Rect [50 50 50 70] → zero width → skipped
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body);
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [50 50 50 70] /AP << /N 5 0 R >> >>",
        );

        let bytes = build_pdf("/Annots [4 0 R]", &[(n4, obj4_bytes), (n5, obj5_bytes)]);
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();
        assert_eq!(count, 0, "zero-dim rect should be skipped");
    }

    // -----------------------------------------------------------------------
    // Test: XObject without /BBox is skipped (line 149)
    // -----------------------------------------------------------------------
    #[test]
    fn xobj_without_bbox_is_skipped() {
        // Form XObject stream without /BBox entry
        let no_bbox_xobj = "<< /Type /XObject /Subtype /Form /Length 0 >>\nstream\n\nendstream\n";
        let (n5, obj5_bytes) = obj_wrap(5, no_bbox_xobj.as_bytes().to_vec());
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [50 50 150 70] /AP << /N 5 0 R >> >>",
        );

        let bytes = build_pdf("/Annots [4 0 R]", &[(n4, obj4_bytes), (n5, obj5_bytes)]);
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();
        assert_eq!(count, 0, "XObject without /BBox should be skipped");
    }

    // -----------------------------------------------------------------------
    // Test: an invalid /BBox short-circuits before /Rect is ever dereferenced
    // -----------------------------------------------------------------------
    #[test]
    fn invalid_bbox_short_circuits_before_rect_is_dereferenced() {
        // qpdf's `if (!(bbox_obj.isRectangle() && rect_obj.isRectangle()))`
        // (`QPDFAnnotationObjectHelper.cc:161-163`) short-circuits on `&&`:
        // /BBox is dereferenced first, and a non-rectangle /BBox means
        // /Rect is never touched at all. Object 6's body is malformed (a
        // bare `6 0 R` with no valid object syntax, producing an "expected
        // endobj" repair warning if it is ever resolved) -- resolving it
        // would be directly observable via `repair_diagnostics()`.
        let no_bbox_xobj = "<< /Type /XObject /Subtype /Form /Length 0 >>\nstream\n\nendstream\n";
        let (n5, obj5_bytes) = obj_wrap(5, no_bbox_xobj.as_bytes().to_vec());
        let (n6, obj6_bytes) = obj_wrap(6, b"6 0 R".to_vec());
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect 6 0 R /AP << /N 5 0 R >> >>",
        );

        let bytes = build_pdf(
            "/Annots [4 0 R]",
            &[(n4, obj4_bytes), (n5, obj5_bytes), (n6, obj6_bytes)],
        );
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        flatten_annotations_qpdf(&mut pdf, 0, 0).unwrap();

        let diagnostics = pdf.repair_diagnostics().entries().to_vec();
        assert!(
            diagnostics
                .iter()
                .all(|d| !d.message_string().contains("object 6")),
            "a non-rectangle /BBox must short-circuit before /Rect (object 6) is ever \
             resolved: {diagnostics:?}"
        );
    }

    // -----------------------------------------------------------------------
    // Test: degenerate transformed BBox (zero-area matrix) is skipped (line 175)
    // -----------------------------------------------------------------------
    #[test]
    fn degenerate_transformed_bbox_is_skipped() {
        // /Matrix [0 0 0 0 0 0] collapses all corners to (0,0) → tw=0, th=0
        let xobj_str = "<< /Type /XObject /Subtype /Form /BBox [0 0 100 20] /Matrix [0 0 0 0 0 0] /Length 0 >>\nstream\n\nendstream\n";
        let (n5, obj5_bytes) = obj_wrap(5, xobj_str.as_bytes().to_vec());
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [50 50 150 70] /AP << /N 5 0 R >> >>",
        );

        let bytes = build_pdf("/Annots [4 0 R]", &[(n4, obj4_bytes), (n5, obj5_bytes)]);
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();
        assert_eq!(count, 0, "degenerate transformed BBox should be skipped");
    }

    // -----------------------------------------------------------------------
    // Test: /XObject as indirect ref in /Resources (lines 203-206)
    // -----------------------------------------------------------------------
    #[test]
    fn resources_xobject_as_indirect_ref() {
        // Build a PDF with /Resources/XObject as an indirect reference
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body);
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [50 50 150 70] /AP << /N 5 0 R >> >>",
        );
        // obj 6: an XObject dictionary as indirect object (will be referenced by /Resources)
        let (n6, obj6_bytes) = obj_dict(6, "<< /ExistingEntry 5 0 R >>");

        // Page has /Resources with /XObject pointing to obj 6 (indirect ref)
        let bytes = build_pdf(
            "/Annots [4 0 R] /Resources << /XObject 6 0 R >>",
            &[(n4, obj4_bytes), (n5, obj5_bytes), (n6, obj6_bytes)],
        );
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();
        assert_eq!(count, 1);

        let content = page_content_bytes(&mut pdf, page_ref).unwrap();
        assert!(
            content.windows(2).any(|w| w == b"Do"),
            "content should contain Do"
        );
    }

    // -----------------------------------------------------------------------
    // Test: XObject name collision forces loop to find unique name (line 223)
    // -----------------------------------------------------------------------
    #[test]
    fn xobj_name_collision_forces_unique_name() {
        // Pre-populate /Resources/XObject with Fxo1 so the loop must increment
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body);
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [50 50 150 70] /AP << /N 5 0 R >> >>",
        );

        let bytes = build_pdf(
            "/Annots [4 0 R] /Resources << /XObject << /Fxo1 5 0 R >> >>",
            &[(n4, obj4_bytes), (n5, obj5_bytes)],
        );
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();
        assert_eq!(count, 1);

        // The content should contain Fxo2 (since Fxo1 was taken)
        let content = page_content_bytes(&mut pdf, page_ref).unwrap();
        let content_str = String::from_utf8_lossy(&content);
        assert!(
            content_str.contains("Fxo2"),
            "expected Fxo2 due to name collision, got: {content_str}"
        );
    }

    // -----------------------------------------------------------------------
    // Test: the /Fxo collision scan covers every /Resources category, not just
    // /XObject. qpdf calls `resources.getUniqueResourceName("/Fxo", next_fx)`
    // (QPDFPageDocumentHelper.cc:119) without a pre-collected name set, so the
    // candidate is tested against getResourceNames()
    // (QPDFObjectHandle.cc:1156-1170) -- the union of the keys of every
    // dictionary-valued top-level entry. A page whose /Font already holds
    // /Fxo1 therefore makes qpdf 11.9.0 emit /Fxo2, verified against the
    // pinned binary on this exact shape.
    // -----------------------------------------------------------------------
    #[test]
    fn xobj_name_collision_scan_spans_every_resource_category() {
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body);
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [50 50 150 70] /AP << /N 5 0 R >> >>",
        );
        let (n6, obj6_bytes) =
            obj_dict(6, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");

        // /Fxo1 lives in /Font, and /XObject is absent entirely: a scan
        // restricted to /XObject would see no conflict and pick /Fxo1.
        let bytes = build_pdf(
            "/Annots [4 0 R] /Resources << /Font << /Fxo1 6 0 R >> >>",
            &[(n4, obj4_bytes), (n5, obj5_bytes), (n6, obj6_bytes)],
        );
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();
        assert_eq!(count, 1);

        let content = page_content_bytes(&mut pdf, page_ref).unwrap();
        let content_str = String::from_utf8_lossy(&content);
        assert!(
            content_str.contains("/Fxo2 Do"),
            "a /Font entry named /Fxo1 must push the appearance XObject to /Fxo2, got: {content_str}"
        );

        // The registered /XObject key must agree with the content stream, and
        // the colliding /Font entry must be left untouched.
        let resources = pdf
            .get_object_handle(page_ref)
            .try_get_key(b"/Resources")
            .unwrap();
        let xobject = resources.try_get_key(b"/XObject").unwrap();
        assert!(xobject.try_has_key(b"/Fxo2").unwrap());
        assert!(!xobject.try_has_key(b"/Fxo1").unwrap());
        let font = resources.try_get_key(b"/Font").unwrap();
        assert!(font.try_has_key(b"/Fxo1").unwrap());
    }

    // -----------------------------------------------------------------------
    // Test: the cross-category scan composes with the suffix cursor that
    // persists across annotations. With collisions scattered over /Font
    // (/Fxo1) and /ExtGState (/Fxo3, /Fxo4), qpdf 11.9.0 emits /Fxo2, /Fxo5
    // and /Fxo6 for three annotations -- verified against the pinned binary
    // on this exact shape. A scan restricted to /XObject would instead emit
    // the unbroken run /Fxo1, /Fxo2, /Fxo3.
    // -----------------------------------------------------------------------
    #[test]
    fn xobj_name_collision_scan_composes_with_the_persistent_suffix_cursor() {
        let mut objects = Vec::new();
        let mut annots = String::new();
        for (annot_num, ap_num) in [(20u32, 21u32), (22, 23), (24, 25)] {
            let (ap_n, ap_bytes) = obj_wrap(ap_num, make_xobj_stream([0.0, 0.0, 100.0, 20.0], b""));
            let (an_n, an_bytes) = obj_dict(
                annot_num,
                &format!(
                    "<< /Type /Annot /Subtype /Widget /Rect [50 50 150 70] \
                     /AP << /N {ap_num} 0 R >> >>"
                ),
            );
            objects.push((an_n, an_bytes));
            objects.push((ap_n, ap_bytes));
            annots.push_str(&format!("{annot_num} 0 R "));
        }
        let (n6, obj6_bytes) =
            obj_dict(6, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
        objects.push((n6, obj6_bytes));

        let bytes = build_pdf(
            &format!(
                "/Annots [{}] /Resources << /Font << /Fxo1 6 0 R >> \
                 /ExtGState << /Fxo3 6 0 R /Fxo4 6 0 R >> >>",
                annots.trim_end()
            ),
            &objects,
        );
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();
        assert_eq!(count, 3);

        let content = page_content_bytes(&mut pdf, page_ref).unwrap();
        let content_str = String::from_utf8_lossy(&content);
        for expected in ["/Fxo2 Do", "/Fxo5 Do", "/Fxo6 Do"] {
            assert!(
                content_str.contains(expected),
                "expected {expected} in flattened content, got: {content_str}"
            );
        }
        assert!(
            !content_str.contains("/Fxo1 Do") && !content_str.contains("/Fxo3 Do"),
            "no candidate may reuse a name already held by another category, got: {content_str}"
        );
    }

    // -----------------------------------------------------------------------
    // Test: a skipped (zero-content) candidate must not consume an /Fxo
    // number, matching qpdf's QPDFObjectHandle::getUniqueResourceName
    // contract ("min_suffix should be the value used, not the next value")
    // and QPDFPageDocumentHelper.cc's `++next_fx` living inside the
    // `!content.empty()` branch.
    // -----------------------------------------------------------------------
    #[test]
    fn skipped_annotation_does_not_consume_an_xobj_name() {
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body.clone());
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [0 0 100 20] /AP << /N 5 0 R >> >>",
        );

        // Zero-width /BBox: get_page_content_for_appearance's transformed-bbox
        // zero-area gate produces empty content for this one, so qpdf would
        // never advance next_fx past the candidate it tried here.
        let zero_area_body = make_xobj_stream([0.0, 0.0, 0.0, 20.0], b"");
        let (n7, obj7_bytes) = obj_wrap(7, zero_area_body);
        let (n6, obj6_bytes) = obj_dict(
            6,
            "<< /Type /Annot /Subtype /Widget /Rect [0 0 100 20] /AP << /N 7 0 R >> >>",
        );

        let (n9, obj9_bytes) = obj_wrap(9, xobj_body);
        let (n8, obj8_bytes) = obj_dict(
            8,
            "<< /Type /Annot /Subtype /Widget /Rect [0 0 100 20] /AP << /N 9 0 R >> >>",
        );

        let bytes = build_pdf(
            "/Annots [4 0 R 6 0 R 8 0 R]",
            &[
                (n4, obj4_bytes),
                (n5, obj5_bytes),
                (n6, obj6_bytes),
                (n7, obj7_bytes),
                (n8, obj8_bytes),
                (n9, obj9_bytes),
            ],
        );
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();
        assert_eq!(
            count, 2,
            "the zero-area annotation must be skipped, not flattened"
        );

        let content = page_content_bytes(&mut pdf, page_ref).unwrap();
        let content_str = String::from_utf8_lossy(&content);
        assert!(
            content_str.contains("Fxo1"),
            "first annotation must use Fxo1, got: {content_str}"
        );
        assert!(
            content_str.contains("Fxo2"),
            "third annotation must reuse Fxo2 (skipped candidate must not be consumed), got: {content_str}"
        );
        assert!(
            !content_str.contains("Fxo3"),
            "the skipped zero-area annotation must not have consumed a name, got: {content_str}"
        );
    }

    // -----------------------------------------------------------------------
    // Test: a page whose only annotation candidate produces empty flatten
    // content must not create /Resources/XObject at all. qpdf's
    // `resources.mergeResources("<< /XObject << >> >>"_qpdf)` runs only
    // inside the `!content.empty()` branch (`QPDFPageDocumentHelper.cc:123`);
    // creating /XObject unconditionally for a page whose selected candidate
    // yields nothing (e.g. a malformed zero-area appearance) is a regression
    // this test guards against.
    // -----------------------------------------------------------------------
    #[test]
    fn empty_flatten_content_does_not_create_xobject_dict() {
        // Zero-width /BBox produces empty flatten content (same technique as
        // skipped_annotation_does_not_consume_an_xobj_name), and this is the
        // *only* candidate on the page.
        let zero_area_body = make_xobj_stream([0.0, 0.0, 0.0, 20.0], b"");
        let (n5, obj5_bytes) = obj_wrap(5, zero_area_body);
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [0 0 100 20] /AP << /N 5 0 R >> >>",
        );

        let bytes = build_pdf("/Annots [4 0 R]", &[(n4, obj4_bytes), (n5, obj5_bytes)]);
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();
        assert_eq!(count, 0, "the zero-area annotation must produce no output");

        let page = pdf.get_object_handle(page_ref);
        page.try_is_scalar().unwrap();
        let resources = page.try_get_key(b"/Resources").unwrap();
        resources.try_is_scalar().unwrap();
        let xobject = resources.try_get_key(b"/XObject").unwrap();
        xobject.try_is_scalar().unwrap();
        assert!(
            xobject.peek_is_null(),
            "no candidate produced content, so /Resources/XObject must not be created"
        );
    }

    // -----------------------------------------------------------------------
    // Test: two pages sharing an indirect /Resources/XObject dictionary.
    // Flattening one page must privatize its own /XObject dict (mirroring
    // qpdf's `resources.mergeResources("<< /XObject << >> >>"_qpdf)`
    // privatize-or-create idiom, `QPDFPageDocumentHelper.cc:123`) rather than
    // mutating the shared indirect object in place, which would leak the new
    // /FxoN entry onto every other page still referencing it.
    // -----------------------------------------------------------------------
    #[test]
    fn shared_indirect_xobject_dict_is_privatized_per_page() {
        // obj 7: an indirect /XObject dictionary shared by two pages.
        let (n7, obj7_bytes) = obj_dict(7, "<< /Im1 10 0 R >>");
        let (n10, obj10_bytes) = obj_wrap(
            10,
            b"<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 /Length 1 >>\nstream\n\x00\nendstream\n".to_vec(),
        );

        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n8, obj8_bytes) = obj_wrap(8, xobj_body.clone());
        let (n9, obj9_bytes) = obj_wrap(9, xobj_body);
        let (n5, obj5_bytes) = obj_dict(
            5,
            "<< /Type /Annot /Subtype /Widget /Rect [10 10 100 100] /AP << /N 8 0 R >> >>",
        );
        let (n6, obj6_bytes) = obj_dict(
            6,
            "<< /Type /Annot /Subtype /Widget /Rect [10 10 100 100] /AP << /N 9 0 R >> >>",
        );

        let mut pdf_bytes = Vec::new();
        pdf_bytes.extend_from_slice(b"%PDF-1.4\n");
        let mut offsets: Vec<(u32, u64)> = Vec::new();
        let mut push = |pdf: &mut Vec<u8>, num: u32, body: &[u8]| {
            offsets.push((num, pdf.len() as u64));
            pdf.extend_from_slice(body);
        };
        push(
            &mut pdf_bytes,
            1,
            b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n",
        );
        push(
            &mut pdf_bytes,
            2,
            b"2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n",
        );
        push(
            &mut pdf_bytes,
            3,
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /XObject 7 0 R >> /Annots [5 0 R] >>\nendobj\n",
        );
        push(
            &mut pdf_bytes,
            4,
            b"4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /XObject 7 0 R >> /Annots [6 0 R] >>\nendobj\n",
        );
        for (num, body) in [
            (n5, &obj5_bytes),
            (n6, &obj6_bytes),
            (n7, &obj7_bytes),
            (n8, &obj8_bytes),
            (n9, &obj9_bytes),
            (n10, &obj10_bytes),
        ] {
            push(&mut pdf_bytes, num, body);
        }

        let xref_start = pdf_bytes.len() as u64;
        let max_num = offsets.iter().map(|(n, _)| *n).max().unwrap();
        let total = max_num as usize + 1;
        let mut xref = format!("xref\n0 {total}\n0000000000 65535 f \n");
        for i in 1u32..=max_num {
            let off = offsets
                .iter()
                .find(|(n, _)| *n == i)
                .map(|(_, off)| *off)
                .unwrap_or(0);
            xref.push_str(&format!("{off:010} 00000 n \n"));
        }
        pdf_bytes.extend_from_slice(xref.as_bytes());
        pdf_bytes.extend_from_slice(
            format!("trailer\n<< /Size {total} /Root 1 0 R >>\nstartxref\n{xref_start}\n%%EOF\n")
                .as_bytes(),
        );

        let mut pdf = Pdf::open(Cursor::new(pdf_bytes)).unwrap();
        let page1_ref = ObjectRef::new(3, 0);
        let page2_ref = ObjectRef::new(4, 0);

        let count = flatten_annotations_on_page(&mut pdf, page1_ref, FlattenMode::All).unwrap();
        assert_eq!(count, 1);

        // Page 1's /Resources/XObject must now be a privatized (direct)
        // dictionary carrying the new Fxo entry.
        let page1 = pdf.get_object_handle(page1_ref);
        page1.try_is_scalar().unwrap();
        let resources1 = page1.try_get_key(b"/Resources").unwrap();
        resources1.try_is_scalar().unwrap();
        let xobject1 = resources1.try_get_key(b"/XObject").unwrap();
        xobject1.try_is_scalar().unwrap();
        assert!(
            !xobject1.is_indirect(),
            "flattening must privatize a shared indirect /XObject dict"
        );
        assert!(xobject1.try_has_key(b"/Fxo1").unwrap());

        // The original shared object (obj 7) must be untouched: still only
        // /Im1, no leaked /Fxo1 -- this is what page 2 (still pointing at the
        // original indirect ref) would see.
        let original = pdf.get_object_handle(ObjectRef::new(7, 0));
        original.try_is_scalar().unwrap();
        assert!(
            original.try_has_key(b"/Im1").unwrap(),
            "original shared dict must retain its own entry"
        );
        assert!(
            !original.try_has_key(b"/Fxo1").unwrap(),
            "flattening page 1 must not leak /Fxo1 into the shared object page 2 still uses"
        );

        // Page 2's /Resources/XObject must still be the original, untouched
        // indirect reference.
        let page2 = pdf.get_object_handle(page2_ref);
        page2.try_is_scalar().unwrap();
        let resources2 = page2.try_get_key(b"/Resources").unwrap();
        resources2.try_is_scalar().unwrap();
        let xobject2 = resources2.try_get_key(b"/XObject").unwrap();
        assert_eq!(xobject2.object_ref(), Some(ObjectRef::new(7, 0)));
    }

    // -----------------------------------------------------------------------
    // Test: page content not ending in newline gets one appended (line 247)
    // -----------------------------------------------------------------------
    #[test]
    fn page_content_without_trailing_newline_gets_newline() {
        // Content stream that does NOT end in '\n'
        // We need to put raw content bytes in the page — use a content stream obj
        let content_data = b"BT /F1 12 Tf 100 700 Td (hello) Tj ET"; // no trailing newline
        let content_len = content_data.len();
        let stream_header = format!("<< /Length {content_len} >>\nstream\n");
        let mut stream_bytes = stream_header.into_bytes();
        stream_bytes.extend_from_slice(content_data);
        stream_bytes.extend_from_slice(b"\nendstream\n");
        let (n6, obj6_bytes) = obj_wrap(6, stream_bytes);

        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body);
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [50 50 150 70] /AP << /N 5 0 R >> >>",
        );

        // Page with /Contents pointing to obj 6 and /Annots
        let bytes = build_pdf(
            "/Annots [4 0 R] /Contents 6 0 R",
            &[(n4, obj4_bytes), (n5, obj5_bytes), (n6, obj6_bytes)],
        );
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();
        assert_eq!(count, 1);

        let content = page_content_bytes(&mut pdf, page_ref).unwrap();
        assert!(
            content.windows(2).any(|w| w == b"Do"),
            "content should contain Do"
        );
    }

    // -----------------------------------------------------------------------
    // Test: Screen mode with NoView flag skips annotation (lines 110,112)
    // -----------------------------------------------------------------------
    #[test]
    fn screen_mode_skips_noview_annotation() {
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body);
        // F=0x20 = NoView bit set, no Print bit
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [0 0 100 20] /F 32 /AP << /N 5 0 R >> >>",
        );

        let bytes = build_pdf("/Annots [4 0 R]", &[(n4, obj4_bytes), (n5, obj5_bytes)]);
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::Screen).unwrap();
        assert_eq!(
            count, 0,
            "NoView annotation should be skipped in Screen mode"
        );
    }

    // -----------------------------------------------------------------------
    // Test: Hidden annotation skipped in Print mode (line 109)
    // -----------------------------------------------------------------------
    #[test]
    fn print_mode_skips_hidden_annotation() {
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body);
        // F = Hidden(0x2) | Print(0x4) = 0x6
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [0 0 100 20] /F 6 /AP << /N 5 0 R >> >>",
        );

        let bytes = build_pdf("/Annots [4 0 R]", &[(n4, obj4_bytes), (n5, obj5_bytes)]);
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let page_ref = ObjectRef::new(3, 0);

        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::Print).unwrap();
        assert_eq!(
            count, 0,
            "Hidden+Print annotation should be skipped in Print mode"
        );
    }

    // -----------------------------------------------------------------------
    // Test: a non-dictionary /XObject resource does not block flattening.
    // -----------------------------------------------------------------------
    #[test]
    fn resources_xobject_indirect_ref_to_non_dict_does_not_block_flattening() {
        // qpdf's mergeResources is a no-op for a destination category whose
        // type does not match the source dictionary (QPDFObjectHandle.cc:
        // 1066-1068). The malformed /XObject therefore remains untouched,
        // but it must not prevent the appearance from being flattened.
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body);
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [50 50 150 70] /AP << /N 5 0 R >> >>",
        );
        // obj 6: a non-dict object (Integer), used as /XObject ref
        let (n6, obj6_bytes) = obj_dict(6, "42"); // integer as standalone object

        let bytes = build_pdf(
            "/Annots [4 0 R] /Resources << /XObject 6 0 R >>",
            &[(n4, obj4_bytes), (n5, obj5_bytes), (n6, obj6_bytes)],
        );
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();

        // Override obj 6 to be a non-dict value to trigger the fallback path.
        let non_dict_ref = ObjectRef::new(6, 0);
        pdf.replace_object(non_dict_ref, ObjectHandle::integer(42))
            .unwrap();

        let page_ref = ObjectRef::new(3, 0);
        let count = flatten_annotations_on_page(&mut pdf, page_ref, FlattenMode::All).unwrap();
        assert_eq!(count, 1, "should flatten even when /XObject ref → non-dict");

        let content = page_content_bytes(&mut pdf, page_ref).unwrap();
        assert!(content.windows(2).any(|w| w == b"Do"));

        let page = pdf.get_object_handle(page_ref);
        page.try_is_scalar().unwrap();
        let resources = page.try_get_key(b"/Resources").unwrap();
        resources.try_is_scalar().unwrap();
        let xobject = resources.try_get_key(b"/XObject").unwrap();
        xobject.try_is_scalar().unwrap();
        assert_eq!(xobject.peek_as_integer(), Some(42));
    }

    #[test]
    fn flatten_rotation_reanalyzes_after_flatten_annotations_removes_acroform() {
        // qpdf's `flattenAnnotations` (`QPDFPageDocumentHelper.cc:56-77`)
        // analyzes through a scope-local `QPDFAcroFormDocumentHelper` that is
        // discarded on return, so a later `flattenRotation` step
        // (`make_afdh()`, `QPDFJob.cc:2185-2193`) always constructs a fresh
        // helper that observes the current (post-removal) state. flpdf's
        // shared `Pdf::acroform_cache` must reproduce that guarantee: a
        // widget that survives flatten-annotations (no /AP at all) must not
        // cause /AcroForm to be recreated when flatten-rotation later
        // constructs another `AcroFormDocumentHelper` for the same source.
        let xobj_body = make_xobj_stream([0.0, 0.0, 100.0, 20.0], b"");
        let (n5, obj5_bytes) = obj_wrap(5, xobj_body);

        // obj 4: Print bit set (0x04) -> flattened by Print mode.
        let (n4, obj4_bytes) = obj_dict(
            4,
            "<< /Type /Annot /Subtype /Widget /Rect [0 0 100 20] /F 4 /FT /Btn /T (a) /AP << /N 5 0 R >> >>",
        );
        // obj 7: no /AP at all -> qpdf never removes/flattens it, it stays
        // in /Annots verbatim (QPDFPageDocumentHelper.cc:127-135's final
        // `else { new_annots.push_back(...) }` branch).
        let (n7, obj7_bytes) = obj_dict(
            7,
            "<< /Type /Annot /Subtype /Widget /Rect [100 0 200 20] /F 0 /FT /Btn /T (b) >>",
        );

        let bytes = build_pdf(
            "/Annots [4 0 R 7 0 R] /Rotate 90",
            &[(n4, obj4_bytes), (n5, obj5_bytes), (n7, obj7_bytes)],
        );
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        register_acroform_fields(&mut pdf, &[ObjectRef::new(4, 0), ObjectRef::new(7, 0)]);

        // Print mode: required=0x4, forbidden=0x3 (matches CliFlattenMode::Print).
        flatten_annotations_qpdf(&mut pdf, 0x4, 0x3).unwrap();

        let root_ref = pdf.root_ref().unwrap();
        let root_after_flatten = pdf.get_object_handle(root_ref);
        root_after_flatten.try_is_scalar().unwrap();
        assert!(
            !root_after_flatten.try_has_key(b"/AcroForm").unwrap(),
            "/AcroForm must be removed once every widget lacks /NeedAppearances"
        );

        crate::job::flatten_rotation_on_document(&mut pdf).unwrap();

        let root_after_rotation = pdf.get_object_handle(root_ref);
        root_after_rotation.try_is_scalar().unwrap();
        assert!(
            !root_after_rotation.try_has_key(b"/AcroForm").unwrap(),
            "flatten_rotation must not resurrect /AcroForm from a stale \
             pre-removal AcroForm association cache"
        );
    }

    #[test]
    fn flatten_annotations_reports_a_catalog_invalidated_after_the_page_walk() {
        // qpdf's getAllPages() skips its own getRoot() once the page list is
        // cached (`QPDF_pages.cc:41-47` guards on `m->all_pages.empty()`), so
        // a catalog invalidated after the walk is only reported by the
        // flattenAnnotations tail `getRoot().removeKey("/AcroForm")`
        // (`QPDFPageDocumentHelper.cc:76-78`). A live qpdf 11.9.0 probe on
        // this shape returns the cached page list and then throws
        // "unable to find /Root dictionary" from flattenAnnotations.
        let bytes = build_pdf("", &[]);
        let mut pdf = Pdf::open(Cursor::new(bytes)).unwrap();
        let root_ref = pdf.root_ref().unwrap();
        pdf.replace_object(
            root_ref,
            crate::ObjectHandle::array(vec![crate::ObjectHandle::integer(1)]),
        )
        .unwrap();

        let error = flatten_annotations_qpdf(&mut pdf, 0, 0)
            .expect_err("an invalidated catalog must surface qpdf's getRoot failure");
        assert!(
            matches!(
                error,
                crate::Error::QpdfExc(ref exc)
                    if exc.get_message_detail() == b"unable to find /Root dictionary"
            ),
            "unexpected error: {error:?}"
        );
    }
}
