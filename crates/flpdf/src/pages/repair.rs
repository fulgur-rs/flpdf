//! Repair the page tree before optimization and return its effective page order.
//! The normal non-linearized writer does not call this path.
//!
//! qpdf correspondence: QPDF_pages.cc page-tree preparation responsibilities.
//!

use std::collections::{BTreeSet, HashSet};
use std::io::{Read, Seek};

use crate::object_handle::{ObjectHandle, ObjectHandleIdentity};
use crate::qpdf_obj_gen::ObjGen;
use crate::ObjectRef;
use crate::{Error, ErrorCode, Exc, Pdf, Result};

/// The effective `/Pages` root and leaf order after qpdf-compatible repair.
///
/// Returned by [`prepare_for_optimization`]; see that function for what "repair" covers.
#[derive(Debug, Clone)]
pub struct PreparedPages {
    /// The effective `/Pages` root, after correcting a catalog whose `/Pages` points
    /// into the tree instead of at the true root.
    pub root: PageTreeRoot,
    /// Every `Page` leaf in document order, with qpdf's `getAllPagesInternal` repairs
    /// applied (see [`prepare_for_optimization`]).
    pub pages: Vec<ObjectHandle>,
}

/// Location of the repaired `/Pages` root.
///
/// qpdf's object handles preserve a direct `/Pages` dictionary embedded in the
/// catalog. `Direct` therefore records its catalog owner instead of minting an
/// object for the page-tree root.
#[derive(Debug, Clone)]
pub enum PageTreeRoot {
    Indirect(ObjectHandle),
    Direct {
        catalog: ObjectHandle,
    },
    /// The `/Pages` root is direct and its Catalog is also direct in the
    /// trailer. The Catalog itself has no `ObjectRef`; consumers recover the
    /// same canonical handle through `Pdf::root_handle()`.
    DirectCatalog,
}

/// Repair the `/Pages` tree and return its effective root and leaf order.
///
/// # Errors
///
/// Propagates any [`Error`] from resolving an object while walking the tree, and
/// follows qpdf's unbounded default page-tree walk and returns
/// [`Error::Unsupported`] only for other traversal failures.
pub fn prepare_for_optimization<R: Read + Seek>(pdf: &mut Pdf<R>) -> Result<Option<PreparedPages>> {
    prepare_for_optimization_canonical(pdf, None)
}

/// Like [`prepare_for_optimization`], but uses the caller's page-tree depth
/// bound for both qpdf-style repair and page enumeration.
pub(crate) fn prepare_for_optimization_with_max_depth<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    max_depth: usize,
) -> Result<Option<PreparedPages>> {
    prepare_for_optimization_canonical(pdf, Some(max_depth))
}

/// Canonical qpdf-style page-tree preparation.
///
/// The complete repair walk is intentionally expressed in terms of live
/// [`ObjectHandle`]s. This is the `QPDF::getAllPages` / `getAllPagesInternal`
/// boundary (`libqpdf/QPDF_pages.cc:39-150`): the catalog, `/Pages` root,
/// `/Kids` array, and every leaf all retain their canonical identity while
/// repair mutates them.
fn prepare_for_optimization_canonical<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    max_depth: Option<usize>,
) -> Result<Option<PreparedPages>> {
    if max_depth.is_none() {
        if let Some(cached) = pdf.cached_page_list() {
            pdf.mark_get_all_pages_called();
            return Ok(Some(cached));
        }
    } else {
        // The public qpdf path has one fixed traversal contract. A caller
        // using flpdf's explicit test/depth variant may perform a different
        // repair walk, so it must not leave the default page cache stale.
        pdf.invalidate_page_list_cache();
    }
    pdf.mark_get_all_pages_called();

    let root_candidate = pdf.trailer_key_handle(b"Root");
    if root_candidate.try_is_null()? {
        return Ok(None);
    }
    root_candidate.try_dereference()?;
    if !root_candidate.try_is_dictionary()? {
        return Ok(None);
    }
    let catalog = root_candidate;
    let mut pages = catalog.try_get_key(b"/Pages")?;

    // qpdf corrects a catalog that points into the tree by following
    // `/Parent` until the true root (`QPDF_pages.cc:50-67`). Track raw
    // `ObjGen` identity for indirect slots and canonical handle identity
    // for direct dictionaries that share the same live allocation.
    let mut seen_parent: BTreeSet<ObjGen> = BTreeSet::new();
    // The key hashes only the canonical slot pointer; its Rc is retained so
    // that an allocation cannot be dropped and reused while it is tracked.
    #[allow(
        clippy::mutable_key_type,
        reason = "identity key compares only Rc pointer identity and retains the slot deliberately"
    )]
    let mut seen_parent_direct: HashSet<ObjectHandleIdentity> = HashSet::new();
    let mut changed_pages = false;
    let mut warned = false;
    loop {
        let repeated = if let Some(object_gen) = pages
            .qpdf_obj_gen()
            .filter(|object_gen| object_gen.is_indirect())
        {
            !seen_parent.insert(object_gen)
        } else {
            !seen_parent_direct.insert(pages.identity_key())
        };
        if repeated {
            break;
        }
        // QPDF::getAllPages checks isDictionary before asking the current
        // node for /Parent. This keeps a missing or scalar /Pages value on
        // qpdf's warning-tolerant empty-page path rather than manufacturing
        // a hard page-tree error.
        if !pages.try_is_dictionary()? {
            break;
        }
        if !pages.try_has_key(b"/Parent")? {
            break;
        }
        let parent = pages.try_get_key(b"/Parent")?;
        if parent.try_is_null()? {
            break; // cov:ignore: qpdf-compatible try_has_key hides direct and indirect null values first
        }
        if !warned {
            catalog.warn_if_possible(
                "document page tree root (root -> /Pages) doesn't point to the root of the page tree; attempting to correct",
            )?; // cov:ignore: warning-sink failure is not injectable through the qpdf success oracle
            warned = true;
        }
        pages = parent;
        changed_pages = true;
    }
    if changed_pages {
        catalog.replace_key(b"/Pages", pages.clone())?;
    }

    // qpdf 12.4.3 requires the final node to carry /Kids; hasKey warns for a
    // non-dictionary first (`QPDF_pages.cc:80-84`).
    if !pages.try_has_key(b"/Kids")? {
        return Err(Error::Exc(Exc::new(
            ErrorCode::Pages,
            pdf.input_source_description(),
            "",
            0,
            b"root of pages tree has no /Kids array",
        )));
    }

    let mut state = CanonicalRepairState {
        seen: BTreeSet::new(),
        visited: BTreeSet::new(),
        pages: Vec::new(),
    };
    pdf.invalid_page_found = false;
    if let Err(error) = repair_page_tree_handle(pdf, pages.clone(), &mut state, max_depth) {
        // qpdf clears the partial page list and the invalid-page flag
        // before rethrowing (`QPDF_pages.cc:85-91`).
        pdf.invalid_page_found = false;
        return Err(error);
    }

    let root = match pages
        .qpdf_obj_gen()
        .filter(|object_gen| object_gen.is_indirect())
    {
        Some(_) => PageTreeRoot::Indirect(pages.clone()),
        None if catalog.is_indirect() => PageTreeRoot::Direct {
            catalog: catalog.clone(),
        },
        None => PageTreeRoot::DirectCatalog,
    };
    let prepared = PreparedPages {
        root,
        pages: state.pages,
    };
    if max_depth.is_none() {
        pdf.cache_page_list(&prepared);
    }
    if pdf.invalid_page_found {
        // qpdf 12.4.3 flattens the tree once getAllPages has dropped an
        // invalid kid, so /Kids no longer holds it (`QPDF_pages.cc:94-97`).
        let flattened = crate::page_document_helper::flatten_prepared_pages_tree(pdf, &prepared);
        pdf.invalid_page_found = false;
        flattened?;
    }
    Ok(Some(prepared))
}

struct CanonicalRepairState {
    seen: BTreeSet<ObjGen>,
    visited: BTreeSet<ObjGen>,
    pages: Vec<ObjectHandle>,
}

/// qpdf 12.4.3's `getAllPagesInternal` nesting limit (`QPDF_pages.cc:111`).
const MAX_PAGE_TREE_LEVEL: usize = 100;

/// One suspended `getAllPagesInternal` frame.
///
/// qpdf uses the native call stack for this walk. Keep the same parent-before-
/// child and child-array order while moving the Rust stack frames to the heap,
/// so deeply nested valid trees do not hit the debug thread-stack limit.
struct RepairFrame {
    node: ObjectHandle,
    kids: ObjectHandle,
    next_kid: usize,
    kid_count: usize,
    level: usize,
    media_box: bool,
    resources: bool,
}

/// Canonical qpdf 12.4.3 `Pages::getAllPagesInternal` walk
/// (`QPDF_pages.cc:102-254`).
///
/// qpdf iterates the `/Kids` elements by reference, so a kid converted to an
/// indirect object or dropped as a null replaces its slot in the live array.
fn repair_page_tree_handle<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    node: ObjectHandle,
    state: &mut CanonicalRepairState,
    max_depth: Option<usize>,
) -> Result<()> {
    let mut frames = vec![repair_page_tree_frame(
        pdf, node, state, 0, false, false, max_depth,
    )?];

    while let Some(frame) = frames.last_mut() {
        if frame.next_kid >= frame.kid_count {
            frames.pop();
            continue;
        }

        let index = frame.next_kid;
        frame.next_kid += 1;
        let parent = frame.node.clone();
        let kids = frame.kids.clone();
        let level = frame.level;
        let media_box = frame.media_box;
        let resources = frame.resources;
        let Some(mut kid) = kids.try_array_item(index)? else {
            continue; // cov:ignore: the walk never shortens a /Kids array it is iterating
        };
        let mut errors = 0_u32;

        if !kid.try_is_dictionary()? {
            kid.warn_if_possible("Pages tree includes non-dictionary object; ignoring")?;
            pdf.invalid_page_found = true;
            continue;
        }
        if kid.is_direct() {
            parent.warn_if_possible(
                format!("kid {index} (from 0) is direct; converting to indirect").as_str(),
            )?; // cov:ignore: warning-sink failure is not injectable through the qpdf success oracle
            kid = promote_page_handle(pdf, kid)?;
            kids.set_array_item(index, kid.clone())?;
            errors += 1;
        }
        if kid.try_has_key(b"/Kids")? {
            frames.push(repair_page_tree_frame(
                pdf, kid, state, level, media_box, resources, max_depth,
            )?);
            continue;
        }

        if !media_box && !is_rectangle_handle(&kid.try_get_key(b"/MediaBox")?)? {
            kid.warn_if_possible(
                format!("kid {index} (from 0) MediaBox is undefined; setting to letter / ANSI A")
                    .as_str(),
            )?; // cov:ignore: warning-sink failure is not injectable through the qpdf success oracle
            replace_handle_key(
                &kid,
                b"/MediaBox",
                ObjectHandle::array(vec![
                    ObjectHandle::integer(0),
                    ObjectHandle::integer(0),
                    ObjectHandle::integer(612),
                    ObjectHandle::integer(792),
                ]),
            )?; // cov:ignore: canonical page owners make this replacement infallible here
            errors += 1;
        }
        if !resources && !kid.try_get_key(b"/Resources")?.try_is_dictionary()? {
            errors += 1;
            kid.warn_if_possible(
                format!("kid {index} (from 0) Resources is missing or invalid; repairing").as_str(),
            )?; // cov:ignore: warning-sink failure is not injectable through the qpdf success oracle
            replace_handle_key(&kid, b"/Resources", ObjectHandle::dictionary(Vec::new()))?;
            // cov:ignore: canonical page owners make this replacement infallible here
        }
        let annots = kid.try_get_key(b"/Annots")?;
        if !annots.try_is_null()? {
            if let Some(count) = annots.try_array_len()? {
                let mut seen_annots = BTreeSet::new();
                for annot_index in 0..count {
                    let Some(annot) = annots.try_array_item(annot_index)? else {
                        continue; // cov:ignore: the array length was just read
                    };
                    let Some(annot_gen) = annot
                        .qpdf_obj_gen()
                        .filter(|object_gen| object_gen.is_indirect())
                    else {
                        continue;
                    };
                    if !seen_annots.insert(annot_gen) {
                        kid.warn_if_possible(
                            format!(
                                "kid {index} (from 0) Annots has duplicate entry for annotation {} {}",
                                annot_gen.get_obj(),
                                annot_gen.get_gen()
                            )
                            .as_str(),
                        )?; // cov:ignore: warning-sink failure is not injectable through the qpdf success oracle
                        errors += 1;
                    }
                }
            } else {
                kid.warn_if_possible(
                    format!("kid {index} (from 0) Annots is not an array; removing").as_str(),
                )?; // cov:ignore: warning-sink failure is not injectable through the qpdf success oracle
                kid.remove_key(b"/Annots")?;
                errors += 1;
            }
        }

        let kid_gen = indirect_obj_gen(&kid)?;
        if !state.seen.insert(kid_gen) {
            if !pdf.resolver.reconstructed_xref() {
                parent.warn_if_possible(
                    format!(
                        "kid {index} (from 0) appears more than once in the pages tree; creating a new page object as a copy"
                    )
                    .as_str(),
                )?; // cov:ignore: warning-sink failure is not injectable through the qpdf success oracle
                let copied = kid.shallow_copy()?;
                kid = promote_page_handle(pdf, copied)?;
                state.seen.insert(indirect_obj_gen(&kid)?);
                kids.set_array_item(index, kid.clone())?;
            } else {
                parent.warn_if_possible(
                    format!(
                        "kid {index} (from 0) appears more than once in the pages tree; ignoring duplicate"
                    )
                    .as_str(),
                )?; // cov:ignore: warning-sink failure is not injectable through the qpdf success oracle
                pdf.invalid_page_found = true;
                kids.set_array_item(index, ObjectHandle::null())?;
                continue;
            }
            if !kid.try_get_key(b"/Parent")?.is_same_object_as(&parent) {
                errors += 1;
            }
        }
        if !kid.try_is_dictionary_of_type(b"Page")? {
            kid.warn_if_possible("/Type key should be /Page but is not; overriding")?;
            replace_handle_key(&kid, b"/Type", ObjectHandle::name(b"Page".to_vec()))?;
            errors += 1;
        }
        if pdf.resolver.reconstructed_xref() && errors > 2 {
            parent.warn_if_possible(
                format!("kid {index} (from 0) has too many errors; ignoring page").as_str(),
            )?; // cov:ignore: warning-sink failure is not injectable through the qpdf success oracle
            pdf.invalid_page_found = true;
            kids.set_array_item(index, ObjectHandle::null())?;
            continue;
        }
        state.pages.push(kid);
    }
    Ok(())
}

/// The identity of a leaf that the walk has already made indirect.
fn indirect_obj_gen(kid: &ObjectHandle) -> Result<ObjGen> {
    // cov:ignore-start: every leaf reaching this point is indirect; direct
    // leaves are promoted first.
    kid.qpdf_obj_gen()
        .filter(|object_gen| object_gen.is_indirect())
        .ok_or_else(|| Error::Internal("page-tree leaf lost its indirect identity".to_owned()))
    // cov:ignore-end
}

/// Enter one `getAllPagesInternal` call for `node`, whose caller has seen a
/// `/Kids` key (`QPDF_pages.cc:110-160`).
fn repair_page_tree_frame<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    node: ObjectHandle,
    state: &mut CanonicalRepairState,
    level: usize,
    media_box: bool,
    resources: bool,
    max_depth: Option<usize>,
) -> Result<RepairFrame> {
    if let Some(max_depth) = max_depth.filter(|max_depth| level >= *max_depth) {
        let location = node
            .qpdf_obj_gen()
            .filter(|object_gen| object_gen.is_indirect())
            .map_or_else(
                || "direct /Pages node".to_owned(),
                |object_gen| format!("{} {}", object_gen.get_obj(), object_gen.get_gen()),
            );
        return Err(Error::Unsupported(format!(
            "page tree depth exceeds maximum of {max_depth} at {location}"
        )));
    }
    let level = level + 1;
    if level > MAX_PAGE_TREE_LEVEL {
        return Err(page_tree_node_error(
            pdf,
            &node,
            b"/Pages structure too deeply nested (getAllPages)",
        ));
    }
    if let Some(object_gen) = node
        .qpdf_obj_gen()
        .filter(|object_gen| object_gen.is_indirect())
    {
        if !state.visited.insert(object_gen) {
            return Err(page_tree_node_error(
                pdf,
                &node,
                b"Loop detected in /Pages structure (getAllPages)",
            ));
        }
    }

    if !node.try_is_dictionary_of_type(b"Pages")? {
        node.warn_if_possible("/Type key should be /Pages but is not; overriding")?;
        replace_handle_key(&node, b"/Type", ObjectHandle::name(b"Pages".to_vec()))?;
    }

    let media_box = media_box || is_rectangle_handle(&node.try_get_key(b"/MediaBox")?)?;
    let resources = resources || node.try_get_key(b"/Resources")?.try_is_dictionary()?;
    let kids = node.try_get_key(b"/Kids")?;
    if let Some(object_gen) = kids
        .qpdf_obj_gen()
        .filter(|object_gen| object_gen.is_indirect())
    {
        if !state.visited.insert(object_gen) {
            return Err(page_tree_node_error(
                pdf,
                &node,
                b"Loop detected in /Pages structure (getAllPages)",
            ));
        }
    }
    // qpdf iterates `as_array()`, which is empty for a non-array.
    let kid_count = kids.try_array_len()?.unwrap_or_default();
    Ok(RepairFrame {
        node,
        kids,
        next_kid: 0,
        kid_count,
        level,
        media_box,
        resources,
    })
}

/// `QPDFExc(qpdf_e_pages, file, "object N G", 0, ...)` for a page-tree node
/// (`QPDF_pages.cc:112-127`). A direct node prints as `object 0 0`.
fn page_tree_node_error<R: Read + Seek>(
    pdf: &Pdf<R>,
    node: &ObjectHandle,
    message: &[u8],
) -> Error {
    let object_gen = node.qpdf_obj_gen().unwrap_or(ObjGen::new(0, 0));
    Error::Exc(Exc::new(
        ErrorCode::Pages,
        pdf.input_source_description(),
        format!("object {} {}", object_gen.get_obj(), object_gen.get_gen()),
        0,
        message,
    ))
}

/// Construct qpdf's `QPDFExc(qpdf_e_pages, ...)` for a repeated page-tree
/// node. qpdf uses the document's current `m->last_object_description`, not
/// the repeated node's object number, so preserve that state independently
/// from the rendered `what()` string (`QPDF_pages.cc:81-87`).
pub(crate) fn page_tree_cycle_error<R: Read + Seek>(pdf: &Pdf<R>) -> Error {
    Error::Exc(Exc::new(
        ErrorCode::Pages,
        pdf.input_source_description(),
        pdf.resolver.last_object_description(),
        0,
        b"Loop detected in /Pages structure (getAllPages)",
    ))
}

fn promote_page_handle<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    handle: ObjectHandle,
) -> Result<ObjectHandle> {
    let promoted = pdf.make_indirect_from_object_handle(handle)?;
    Ok(promoted)
}

pub(crate) fn page_ref_from_handle(handle: &ObjectHandle) -> Result<ObjectRef> {
    let object_gen = handle
        .qpdf_obj_gen()
        .filter(|object_gen| object_gen.is_indirect())
        .ok_or_else(|| Error::Unsupported("page handle has no indirect identity".to_owned()))?;
    object_gen.to_object_ref().ok_or_else(|| {
        Error::Unsupported(format!(
            "page object {} {} cannot be represented as a valid ObjectRef",
            object_gen.get_obj(),
            object_gen.get_gen()
        ))
    })
}

impl PreparedPages {
    pub(crate) fn page_refs(self) -> Result<Vec<ObjectRef>> {
        self.pages.iter().map(page_ref_from_handle).collect()
    }
}

fn replace_handle_key(holder: &ObjectHandle, key: &[u8], value: ObjectHandle) -> Result<()> {
    holder.replace_key(key, value)?;
    Ok(())
}

/// qpdf calls `QPDFObjectHandle::isRectangle` here (`QPDF_pages.cc:94,104`),
/// which examines the first four slots before it checks the exact length, so a
/// malformed slot is resolved (and warned about) even in an oversized or
/// undersized array.
fn is_rectangle_handle(value: &ObjectHandle) -> Result<bool> {
    value.try_is_rectangle()
}

#[cfg(test)]
mod tests {
    use super::prepare_for_optimization;
    use super::prepare_for_optimization_with_max_depth;
    use crate::object_handle::ObjectValue;
    use crate::{ObjectHandle, Pdf};
    use std::io::Cursor;

    #[test]
    fn media_box_predicate_scans_slots_before_length_like_qpdf() {
        // QPDF_pages.cc:94 uses isRectangle, which resolves the first four
        // slots before it rejects a wrong-length array, so the malformed
        // indirect slot warns before the kid MediaBox default is applied.
        // Probed with qpdf 11.9.0 `--check`: the object 4 warning comes first.
        for pages_media_box in ["[0 0 4 0 R 1 5]", "[0 4 0 R 1]"] {
            let objects = [
                "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
                format!("<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox {pages_media_box} >>"),
                "<< /Resources << >> /Type /Page /Parent 2 0 R >>".to_string(),
                "foo".to_string(),
            ];
            let mut bytes = b"%PDF-1.4\n".to_vec();
            let mut offsets = Vec::new();
            for (index, body) in objects.iter().enumerate() {
                offsets.push(bytes.len());
                bytes
                    .extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
            }
            let xref_offset = bytes.len();
            bytes.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
            for offset in offsets {
                bytes.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
            }
            bytes.extend_from_slice(
                format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n")
                    .as_bytes(),
            );
            let mut pdf = Pdf::open(Cursor::new(bytes)).expect("fixture should open");
            prepare_for_optimization(&mut pdf)
                .expect("page repair succeeds")
                .expect("the fixture has a page tree");
            let details = pdf
                .repair_diagnostics()
                .entries()
                .iter()
                .map(|warning| warning.get_message_detail().to_vec())
                .collect::<Vec<_>>();
            assert_eq!(
                details,
                vec![
                    b"unknown token while reading object; treating as string".to_vec(),
                    b"kid 0 (from 0) MediaBox is undefined; setting to letter / ANSI A".to_vec(),
                ],
                "{pages_media_box}"
            );
        }
    }

    #[test]
    fn leaf_without_inherited_resources_dictionary_is_repaired_like_qpdf_12() {
        // QPDF_pages.cc:184-193: a leaf whose ancestors carry no /Resources
        // dictionary gets an empty one when its own value is missing or not a
        // dictionary. A /Resources dictionary on an intermediate node covers
        // its whole subtree. Probed with qpdf 12.4.3 `--check`.
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 /MediaBox [0 0 1 1] >>",
            "<< /Type /Page /Parent 2 0 R >>",
            "<< /Type /Page /Parent 2 0 R /Resources [ ] >>",
            "<< /Type /Pages /Parent 2 0 R /Kids [6 0 R] /Count 1 /Resources << >> >>",
            "<< /Type /Page /Parent 5 0 R >>",
        ];
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(bytes.len());
            bytes.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
        }
        let xref_offset = bytes.len();
        bytes.extend_from_slice(b"xref\n0 7\n0000000000 65535 f \n");
        for offset in offsets {
            bytes.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        bytes.extend_from_slice(
            format!("trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n")
                .as_bytes(),
        );
        let mut pdf = Pdf::open(Cursor::new(bytes)).expect("fixture should open");
        prepare_for_optimization(&mut pdf)
            .expect("page repair succeeds")
            .expect("the fixture has a page tree");

        let details = pdf
            .repair_diagnostics()
            .entries()
            .iter()
            .map(|warning| warning.get_message_detail().to_vec())
            .collect::<Vec<_>>();
        assert_eq!(
            details,
            vec![
                b"kid 0 (from 0) Resources is missing or invalid; repairing".to_vec(),
                b"kid 1 (from 0) Resources is missing or invalid; repairing".to_vec(),
            ]
        );
        for (object, repaired) in [(3, true), (4, true), (6, false)] {
            let resources = pdf
                .get_object_handle(crate::ObjectRef::new(object, 0))
                .try_get_key(b"/Resources")
                .expect("read page /Resources");
            if repaired {
                assert!(resources.try_is_dictionary().expect("inspect /Resources"));
                assert!(
                    resources
                        .try_dict_items()
                        .expect("repaired /Resources")
                        .begin()
                        .is_end(),
                    "object {object}"
                );
            } else {
                assert!(resources.try_is_null().expect("inspect /Resources"));
            }
        }
    }

    #[test]
    fn direct_pages_root_depth_error_keeps_its_explicit_location() {
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let object_offset = bytes.len();
        bytes.extend_from_slice(
            b"1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>\nendobj\n",
        );
        let xref_offset = bytes.len();
        bytes.extend_from_slice(
            format!("xref\n0 2\n0000000000 65535 f \n{object_offset:010} 00000 n \n").as_bytes(),
        );
        bytes.extend_from_slice(
            format!("trailer\n<< /Size 2 /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n")
                .as_bytes(),
        );
        let mut pdf = Pdf::open(Cursor::new(bytes)).expect("direct-pages fixture should open");

        let error = prepare_for_optimization_with_max_depth(&mut pdf, 0)
            .expect_err("the explicit depth bound should stop at the direct root");

        assert!(error.to_string().contains("direct /Pages node"));
    }

    #[test]
    fn prepared_pages_keeps_a_raw_page_identity_live() {
        let mut pdf = Pdf::empty().expect("empty PDF should open");
        let catalog = pdf.root_handle().expect("empty PDF has a catalog");
        let pages = catalog
            .try_get_key(b"/Pages")
            .expect("catalog has a page-tree root");
        let raw_page = pdf.get_object_handle_by_raw_identity(3, 65_535);
        raw_page.set_resolved(ObjectValue::Dictionary(
            [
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
            ]
            .into_iter()
            .collect(),
        ));
        pages
            .replace_key(b"/Kids", ObjectHandle::array(vec![raw_page.clone()]))
            .expect("replace page-tree kids");
        pages
            .replace_key(b"/Count", ObjectHandle::integer(1))
            .expect("replace page count");

        let prepared = prepare_for_optimization(&mut pdf)
            .expect("raw page identity must not fail during canonical repair")
            .expect("the empty document has a page tree");

        assert_eq!(prepared.pages.len(), 1);
        assert_eq!(prepared.pages[0].qpdf_obj_gen(), raw_page.qpdf_obj_gen());
        assert_eq!(prepared.pages[0].object_ref(), None);

        crate::optimization::inherited_attrs::push(&mut pdf, &prepared, true, false)
            .expect("raw page identity must survive inherited-attribute push");
        crate::optimization::Optimization::optimize(
            &mut pdf,
            &std::collections::BTreeMap::new(),
            true,
            |_, _| Ok(0),
        )
        .expect("raw page identity must survive qpdf optimization traversal");
    }
}
