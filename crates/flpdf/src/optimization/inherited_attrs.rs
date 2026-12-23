//! Inspect inheritable page values through canonical resolving-handle accessors.
//! Indirect values remain live and absent values do not create a second value
//! snapshot route. The sibling bottom-up attribute climb supplies the
//! corresponding bounded-depth traversal.
//!
//! qpdf correspondence: QPDF_optimization.cc inherited-page-attribute push.
//!
//!
//!
//! Deviation: the descendant walk holds its suspended frames on the heap
//! instead of the native call stack. qpdf recurses in
//! `pushInheritedAttributesToPageInternal` (`QPDF_optimization.cc:159-245`);
//! only the container changes here. The push/pop order, the post-order pop
//! that runs after every kid of a node has been processed, and the
//! `key_ancestors` erase-when-empty invariant are unchanged, so the output
//! bytes are the same for every tree qpdf itself can walk.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use crate::object_handle::is_scalar;
use crate::pages::repair::{PageTreeRoot, PreparedPages};
use crate::qpdf_obj_gen::ObjGen;
use crate::ObjectHandle;
use crate::{Error, Pdf, Result};

const INHERITABLE_KEYS: [&[u8]; 4] = [b"/CropBox", b"/MediaBox", b"/Resources", b"/Rotate"];

/// Reproduce qpdf's inherited-page walk boundary when `/Pages` is not a
/// dictionary. `QPDF_optimization.cc` still asks the null page-tree handle for
/// its keys and iterates the resulting null `/Kids` handle three times while
/// preparing inherited attributes (`:57-118,128-150,160-245`).
pub(crate) fn warn_missing_page_tree<R: Read + Seek>(pdf: &mut Pdf<R>) -> Result<()> {
    let root = pdf.trailer_key_handle(b"Root");
    if root.try_is_null()? {
        return Ok(());
    }
    root.try_dereference()?;
    if !root.try_is_dictionary()? {
        return Ok(());
    }

    let pages = root.try_get_key(b"/Pages")?;
    let _ = pages.try_get_keys()?;
    let kids = pages.try_get_key(b"/Kids")?;
    for _ in 0..3 {
        let _ = kids.try_get_array_n_items()?;
    }
    Ok(())
}

pub(crate) fn push<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    prepared: &PreparedPages,
    allow_changes: bool,
    warn_skipped_keys: bool,
) -> Result<()> {
    // qpdf skips the walk once it has pushed for the current page cache,
    // unless the caller asks for skipped-key warnings
    // (`QPDF_optimization.cc:132-136`).
    if pdf.pushed_inherited_attributes_to_pages && !warn_skipped_keys {
        return Ok(());
    }
    let mut key_ancestors: BTreeMap<&'static [u8], Vec<ObjectHandle>> = BTreeMap::new();
    let mut visited = BTreeSet::new();
    match &prepared.root {
        PageTreeRoot::Indirect(root) => push_internal(
            pdf,
            root.clone(),
            &mut key_ancestors,
            &mut visited,
            allow_changes,
            warn_skipped_keys,
        )?,
        PageTreeRoot::Direct { catalog } => {
            push_direct_root(
                pdf,
                catalog.clone(),
                &mut key_ancestors,
                &mut visited,
                allow_changes,
                warn_skipped_keys,
            )? // cov:ignore: llvm-cov attributes this covered multi-line Direct branch terminator to the call setup
        }
        PageTreeRoot::DirectCatalog => {
            let catalog = pdf.root_handle()?;
            push_direct_root(
                pdf,
                catalog,
                &mut key_ancestors,
                &mut visited,
                allow_changes,
                warn_skipped_keys,
            )? // cov:ignore: llvm-cov attributes this covered multi-line DirectCatalog branch terminator to the call setup
        }
    }
    debug_assert!(
        key_ancestors.values().all(Vec::is_empty),
        "key_ancestors not empty after pushing inherited attributes to pages"
    );
    pdf.pushed_inherited_attributes_to_pages = true;
    Ok(())
}

fn push_direct_root<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    catalog: ObjectHandle,
    key_ancestors: &mut BTreeMap<&'static [u8], Vec<ObjectHandle>>,
    visited: &mut BTreeSet<ObjGen>,
    allow_changes: bool,
    warn_skipped_keys: bool,
) -> Result<()> {
    // cov:ignore-start: PreparedPages::Direct is created and consumed without an intervening public mutation
    let pages = catalog.try_get_key(b"/Pages")?;
    if !pages.try_is_dictionary()? {
        return Ok(());
    }
    // cov:ignore-end
    push_direct_node(
        pdf,
        &pages,
        key_ancestors,
        visited,
        allow_changes,
        warn_skipped_keys,
    )?;
    Ok(())
}

fn push_direct_node<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    dict: &ObjectHandle,
    key_ancestors: &mut BTreeMap<&'static [u8], Vec<ObjectHandle>>,
    visited: &mut BTreeSet<ObjGen>,
    allow_changes: bool,
    warn_skipped_keys: bool,
) -> Result<()> {
    // cov:ignore-start: LLVM maps this covered frame-construction call to an untracked terminator
    let Some(frame) = enter_direct_frame(
        pdf,
        dict.clone(),
        key_ancestors,
        allow_changes,
        warn_skipped_keys,
    )?
    // cov:ignore-end
    else {
        return Ok(());
    };
    walk_inherited_frames(
        pdf,
        vec![frame],
        key_ancestors,
        visited,
        allow_changes,
        warn_skipped_keys,
    )
}

fn push_node_attributes<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    dict: &ObjectHandle,
    key_ancestors: &mut BTreeMap<&'static [u8], Vec<ObjectHandle>>,
    allow_changes: bool,
) -> Result<Vec<&'static [u8]>> {
    let mut own_keys = Vec::new();
    for &key in &INHERITABLE_KEYS {
        let Some(value) = dict
            .try_as_dictionary()?
            .and_then(|entries| entries.get(key).cloned())
        else {
            continue;
        };
        // Resolve the live value before applying qpdf's null-as-absent rule.
        if value.try_is_null()? {
            continue;
        }
        if !allow_changes {
            return Err(Error::Unsupported(
                "optimize detected an inheritable attribute when called in no-change mode"
                    .to_owned(),
            ));
        }
        dict.remove_key(key)?;
        let value = if value.is_indirect() {
            value
        } else if !is_scalar(&value)? {
            pdf.make_indirect_from_object_handle(value)?
        } else {
            value
        };
        key_ancestors.entry(key).or_default().push(value);
        own_keys.push(key);
    }
    Ok(own_keys)
}

fn pop_node_attributes(
    key_ancestors: &mut BTreeMap<&'static [u8], Vec<ObjectHandle>>,
    own_keys: Vec<&'static [u8]>,
) {
    for key in own_keys {
        let stack = key_ancestors
            .get_mut(key)
            .expect("own inherited key must have an ancestor stack");
        stack.pop();
        if stack.is_empty() {
            key_ancestors.remove(key);
        }
    }
}

#[derive(Clone, Copy)]
enum InheritedFrameKind {
    Direct,
    Indirect,
}

/// One suspended `pushInheritedAttributesToPageInternal` frame.
///
/// qpdf uses the native call stack for this walk. Keep the same kid order and
/// the same post-order attribute pop while moving the Rust stack frames to the
/// heap, so deeply nested valid trees do not hit the thread-stack limit.
struct InheritedFrame {
    kind: InheritedFrameKind,
    kids: Vec<ObjectHandle>,
    next_kid: usize,
    own_keys: Vec<&'static [u8]>,
}

fn warn_skipped_pages_keys<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    dict: &ObjectHandle,
    warn_skipped_keys: bool,
    node_ref: Option<ObjGen>,
) -> Result<()> {
    // cov:ignore-start: all production callers pass warn_skipped_keys=false
    if warn_skipped_keys && dict.try_has_key(b"/Parent")? {
        // qpdf builds this description inside the same branch, through
        // `setLastObjectDescription` (`QPDF_optimization.cc:209`).
        let object = node_ref.map_or_else(
            || "Pages object".to_owned(),
            |r| format!("Pages object: object {} {}", r.get_obj(), r.get_gen()),
        );
        for key in dict.try_get_keys()? {
            if !INHERITABLE_KEYS.contains(&key.as_slice())
                && ![b"/Type".as_slice(), b"/Parent", b"/Kids", b"/Count"].contains(&key.as_slice())
            {
                pdf.push_qpdf_warning(crate::Exc::new(
                    crate::ErrorCode::DamagedPdf,
                    pdf.input_description(),
                    object.clone(),
                    0,
                    format!(
                        "Unknown key /{} in /Pages object is being discarded as a result of flattening the /Pages tree",
                        String::from_utf8_lossy(key.strip_prefix(b"/").unwrap_or(&key)),
                    ),
                ))?;
            }
        }
    }
    // cov:ignore-end
    Ok(())
}

fn enter_direct_frame<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    dict: ObjectHandle,
    key_ancestors: &mut BTreeMap<&'static [u8], Vec<ObjectHandle>>,
    allow_changes: bool,
    warn_skipped_keys: bool,
) -> Result<Option<InheritedFrame>> {
    if !is_pages_dictionary(&dict)? {
        return Ok(None);
    }
    let node_ref = dict
        .qpdf_obj_gen()
        .filter(|object_gen| object_gen.is_indirect());
    warn_skipped_pages_keys(pdf, &dict, warn_skipped_keys, node_ref)?;
    let own_keys = push_node_attributes(pdf, &dict, key_ancestors, allow_changes)?;
    let kids = dict
        .try_get_key(b"/Kids")?
        .try_as_array()?
        .unwrap_or_default();
    Ok(Some(InheritedFrame {
        kind: InheritedFrameKind::Direct,
        kids,
        next_kid: 0,
        own_keys,
    }))
}

fn enter_indirect_frame<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    node: ObjectHandle,
    key_ancestors: &mut BTreeMap<&'static [u8], Vec<ObjectHandle>>,
    visited: &mut BTreeSet<ObjGen>,
    allow_changes: bool,
    warn_skipped_keys: bool,
) -> Result<Option<InheritedFrame>> {
    let Some(node_ref) = node
        .qpdf_obj_gen()
        .filter(|object_gen| object_gen.is_indirect())
    else {
        return Ok(None);
    };
    if !visited.insert(node_ref) {
        return Ok(None); // cov:ignore: page-tree repair rejects cycles before inherited-attribute push
    }
    let dict = node;
    if !is_pages_dictionary(&dict)? {
        return Ok(None);
    }
    warn_skipped_pages_keys(pdf, &dict, warn_skipped_keys, Some(node_ref))?;
    let own_keys = push_node_attributes(pdf, &dict, key_ancestors, allow_changes)?;
    let kids = dict
        .try_get_key(b"/Kids")?
        .try_as_array()?
        .unwrap_or_default();
    Ok(Some(InheritedFrame {
        kind: InheritedFrameKind::Indirect,
        kids,
        next_kid: 0,
        own_keys,
    }))
}

fn walk_inherited_frames<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    initial: Vec<InheritedFrame>,
    key_ancestors: &mut BTreeMap<&'static [u8], Vec<ObjectHandle>>,
    visited: &mut BTreeSet<ObjGen>,
    allow_changes: bool,
    warn_skipped_keys: bool,
) -> Result<()> {
    let mut frames = initial;
    while let Some(frame) = frames.last_mut() {
        if frame.next_kid >= frame.kids.len() {
            let finished = frames.pop().expect("frame exists");
            pop_node_attributes(key_ancestors, finished.own_keys);
            continue;
        }

        let kid = frame.kids[frame.next_kid].clone();
        frame.next_kid += 1;
        match frame.kind {
            InheritedFrameKind::Direct => {
                if handle_reference(&kid) {
                    if let Some(child) = push_child_reference(
                        pdf,
                        kid,
                        key_ancestors,
                        visited,
                        allow_changes,
                        warn_skipped_keys,
                    )? {
                        frames.push(child);
                    }
                } else if kid.try_is_dictionary()? && kid.try_has_key(b"/Kids")? {
                    if let Some(child) = enter_direct_frame(
                        pdf,
                        kid,
                        key_ancestors,
                        allow_changes,
                        warn_skipped_keys,
                    )? {
                        frames.push(child);
                    }
                } // cov:ignore: LLVM maps the covered direct-reference frame branch terminator separately
            }
            InheritedFrameKind::Indirect => {
                if handle_reference(&kid) {
                    if let Some(child) = push_child_reference(
                        pdf,
                        kid,
                        key_ancestors,
                        visited,
                        allow_changes,
                        warn_skipped_keys,
                    )? {
                        frames.push(child);
                    }
                } // cov:ignore: LLVM maps the covered indirect-reference frame branch terminator separately
            }
        }
    }
    Ok(())
}

fn push_child_reference<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    kid: ObjectHandle,
    key_ancestors: &mut BTreeMap<&'static [u8], Vec<ObjectHandle>>,
    visited: &mut BTreeSet<ObjGen>,
    allow_changes: bool,
    warn_skipped_keys: bool,
) -> Result<Option<InheritedFrame>> {
    if is_pages_dictionary(&kid)? {
        return enter_indirect_frame(
            pdf,
            kid,
            key_ancestors,
            visited,
            allow_changes,
            warn_skipped_keys,
        );
    }

    if !kid.try_is_dictionary()? {
        return Ok(None); // cov:ignore: page-tree repair guarantees indirect children are dictionaries
    }
    for (&key, values) in key_ancestors.iter() {
        let present = kid.try_has_key(key)?;
        if !present {
            if let Some(value) = values.last() {
                kid.replace_key(key, value.clone())?;
            }
        }
    }
    Ok(None)
}

fn push_internal<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    node: ObjectHandle,
    key_ancestors: &mut BTreeMap<&'static [u8], Vec<ObjectHandle>>,
    visited: &mut BTreeSet<ObjGen>,
    allow_changes: bool,
    warn_skipped_keys: bool,
) -> Result<()> {
    let Some(frame) = enter_indirect_frame(
        pdf,
        node,
        key_ancestors,
        visited,
        allow_changes,
        warn_skipped_keys,
    )?
    else {
        return Ok(());
    };
    walk_inherited_frames(
        pdf,
        vec![frame],
        key_ancestors,
        visited,
        allow_changes,
        warn_skipped_keys,
    )
}

fn is_pages_dictionary(handle: &ObjectHandle) -> Result<bool> {
    handle.try_is_dictionary_of_type(b"Pages")
}

fn handle_reference(handle: &ObjectHandle) -> bool {
    handle.qpdf_obj_gen().is_some_and(ObjGen::is_indirect)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::test_support::NthWriteFailure;
    use crate::pipeline::PipelineHandle;
    use crate::{ObjectHandle, ObjectRef, Pdf};

    fn pdf_bytes(bodies: &[(u32, &[u8])]) -> Vec<u8> {
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = vec![0_u64; bodies.last().map_or(1, |(number, _)| *number as usize + 1)];
        for &(number, body) in bodies {
            offsets[number as usize] = pdf.len() as u64;
            pdf.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
            pdf.extend_from_slice(body);
            pdf.extend_from_slice(b"\nendobj\n");
        }
        let xref = pdf.len() as u64;
        pdf.extend_from_slice(format!("xref\n0 {}\n", offsets.len()).as_bytes());
        pdf.extend_from_slice(b"0000000000 65535 f \n");
        for offset in offsets.into_iter().skip(1) {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                bodies.last().map_or(1, |(number, _)| number + 1)
            )
            .as_bytes(),
        );
        pdf
    }

    fn pdf_with_inherited_scalar_rotate() -> Vec<u8> {
        pdf_bytes(&[
            (1, b"<< /Type /Catalog /Pages 2 0 R >>"),
            (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 /Rotate 90 >>"),
            (
                3,
                b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
            ),
        ])
    }

    fn pdf_with_indirect_inherited_scalar_rotate() -> Vec<u8> {
        pdf_bytes(&[
            (1, b"<< /Type /Catalog /Pages 2 0 R >>"),
            (
                2,
                b"<< /Type /Pages /Kids [3 0 R] /Count 1 /Rotate 5 0 R >>",
            ),
            (
                3,
                b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
            ),
            (5, b"90"),
        ])
    }

    fn pdf_with_unknown_intermediate_pages_key() -> Vec<u8> {
        pdf_bytes(&[
            (1, b"<< /Type /Catalog /Pages 2 0 R >>"),
            (
                2,
                b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 612 792] >>",
            ),
            (
                3,
                b"<< /Type /Pages /Parent 2 0 R /Kids [4 0 R] /Count 1 /Unknown 7 >>",
            ),
            (4, b"<< /Type /Page /Parent 3 0 R >>"),
        ])
    }

    #[test]
    fn no_change_mode_rejects_inheritable_key_before_mutation() {
        let mut pdf = Pdf::open_mem_owned(pdf_with_inherited_scalar_rotate()).unwrap();
        let prepared = crate::pages::repair::prepare_for_optimization(&mut pdf)
            .unwrap()
            .unwrap();
        let PageTreeRoot::Indirect(root) = &prepared.root else {
            // cov:ignore-start: fixture catalog has an indirect /Pages root
            panic!("fixture has an indirect /Pages root");
            // cov:ignore-end
        };
        let root_handle = root;
        root_handle.try_is_scalar().unwrap();
        let before = root_handle.try_get_key(b"/Rotate").unwrap().as_integer();

        let error = push(&mut pdf, &prepared, false, false).unwrap_err();

        assert!(error.to_string().contains("inheritable attribute"));
        assert_eq!(
            root_handle.try_get_key(b"/Rotate").unwrap().as_integer(),
            before
        );
    }

    #[test]
    fn pushing_an_inherited_key_onto_a_leaf_preserves_its_source_extent() {
        // The fixture's page 3 lacks /Rotate, so it actually inherits
        // /Rotate 90 from its /Pages parent -- exercising
        // `push_child_reference`'s `changed` branch, not the unchanged-leaf
        // skip. qpdf's `kid.replaceKey` never clears the leaf's recorded
        // source extent for this same mutation; the leaf's extent here must
        // match.
        let mut pdf = Pdf::open_mem_owned(pdf_with_inherited_scalar_rotate()).unwrap();
        let leaf_ref = ObjectRef::new(3, 0);
        pdf.get_object_handle(leaf_ref).try_dereference().unwrap();
        let before = pdf.get_object_handle(leaf_ref).end_offsets();
        assert_ne!(
            before,
            (-1, -1),
            "fixture leaf must have a real parse extent"
        );

        let prepared = crate::pages::repair::prepare_for_optimization(&mut pdf)
            .unwrap()
            .unwrap();
        push(&mut pdf, &prepared, true, false).unwrap();

        let leaf = pdf.get_object_handle(leaf_ref);
        leaf.try_is_scalar().unwrap();
        assert_eq!(
            leaf.try_get_key(b"/Rotate").unwrap().as_integer(),
            Some(90),
            "leaf must have actually inherited /Rotate"
        );
        assert_eq!(
            pdf.get_object_handle(leaf_ref).end_offsets(),
            before,
            "inheriting a key must not clear the leaf's source extent"
        );
    }

    #[test]
    fn pushing_an_indirect_inherited_key_resolves_before_null_testing() {
        let mut pdf = Pdf::open_mem_owned(pdf_with_indirect_inherited_scalar_rotate()).unwrap();
        let prepared = crate::pages::repair::prepare_for_optimization(&mut pdf)
            .unwrap()
            .unwrap();

        push(&mut pdf, &prepared, true, false).expect("push indirect inherited key");

        let leaf = pdf.get_object_handle(ObjectRef::new(3, 0));
        assert_eq!(
            leaf.try_get_key(b"/Rotate")
                .unwrap()
                .try_as_integer()
                .unwrap(),
            Some(90),
            "an indirect inherited value must not be mistaken for null"
        );
    }

    #[test]
    fn direct_pages_root_walks_direct_descendant_and_reference_kids() {
        let mut pdf = Pdf::open_mem_owned(pdf_bytes(&[
            (
                1,
                b"<< /Type /Catalog /Pages << /Type /Pages /Kids [<< /Type /Pages /Kids [3 0 R] /Count 1 /Rotate 90 >>] /Count 1 >> >>",
            ),
            (
                3,
                b"<< /Type /Page /MediaBox [0 0 612 792] >>",
            ),
        ]))
        .unwrap();
        let prepared = PreparedPages {
            root: PageTreeRoot::Direct {
                catalog: pdf.get_object_handle(ObjectRef::new(1, 0)),
            },
            pages: vec![pdf.get_object_handle(ObjectRef::new(3, 0))],
        };

        push(&mut pdf, &prepared, true, false).expect("direct root walk");

        let page = pdf.get_object_handle(ObjectRef::new(3, 0));
        page.try_is_scalar().expect("resolve direct-root page");
        assert_eq!(page.try_get_key(b"/Rotate").unwrap().as_integer(), Some(90));
    }

    #[test]
    fn warning_mode_reports_unknown_intermediate_pages_key() {
        let mut pdf = Pdf::open_mem_owned(pdf_with_unknown_intermediate_pages_key()).unwrap();
        let prepared = crate::pages::repair::prepare_for_optimization(&mut pdf)
            .unwrap()
            .unwrap();

        push(&mut pdf, &prepared, true, true).unwrap();

        assert!(pdf.repair_diagnostics().entries().iter().any(|diagnostic| {
            diagnostic.message_string().contains("Unknown key /Unknown")
                && diagnostic.message_string().contains("/Pages")
        }));
        let page = prepared.pages[0].clone();
        page.try_is_scalar().unwrap();
        assert!(page.try_has_key(b"/MediaBox").unwrap());
    }

    #[test]
    fn warning_sink_failure_propagates_from_an_intermediate_pages_key() {
        let mut pdf = Pdf::open_mem_owned(pdf_with_unknown_intermediate_pages_key()).unwrap();
        let prepared = crate::pages::repair::prepare_for_optimization(&mut pdf)
            .unwrap()
            .unwrap();
        let logger = crate::Logger::create();
        logger.set_warn(Some(PipelineHandle::new(NthWriteFailure::new(1))));
        pdf.set_logger(logger);

        assert!(matches!(
            push(&mut pdf, &prepared, true, true),
            Err(crate::Error::System(ref message)) if message == "sink write failure 1"
        ));
        assert!(pdf
            .repair_diagnostics()
            .entries()
            .iter()
            .any(|diagnostic| diagnostic.message_string().contains("Unknown key /Unknown")));
    }

    #[test]
    fn deep_page_tree_push_has_no_arbitrary_depth_cap() {
        let mut pdf = Pdf::open_mem_owned(pdf_bytes(&[
            (1, b"<< /Type /Catalog /Pages 2 0 R >>"),
            (2, b"<< /Type /Pages /Kids [] /Count 0 >>"),
        ]))
        .unwrap();
        let depth = 120;
        for depth in 0..depth {
            let number = 2 + depth as u32;
            let child = number + 1;
            let node = ObjectHandle::dictionary(vec![
                (b"/Type".to_vec(), ObjectHandle::name(b"Pages".to_vec())),
                (
                    b"/Kids".to_vec(),
                    ObjectHandle::array(vec![pdf.get_object_handle(ObjectRef::new(child, 0))]),
                ),
                (b"/Count".to_vec(), ObjectHandle::integer(0)),
            ]);
            pdf.replace_object(ObjectRef::new(number, 0), node).unwrap();
        }
        let boundary = ObjectHandle::dictionary(vec![
            (b"/Type".to_vec(), ObjectHandle::name(b"Pages".to_vec())),
            (b"/Kids".to_vec(), ObjectHandle::array(Vec::new())),
            (b"/Count".to_vec(), ObjectHandle::integer(0)),
        ]);
        pdf.replace_object(ObjectRef::new(2 + depth as u32, 0), boundary)
            .unwrap();
        let prepared = PreparedPages {
            root: PageTreeRoot::Indirect(pdf.get_object_handle(ObjectRef::new(2, 0))),
            pages: Vec::new(),
        };

        push(&mut pdf, &prepared, true, false)
            .expect("qpdf's inherited-attribute push has no arbitrary depth cap");
    }

    /// `direct-root-adbe.pdf`'s trailer `/Root` is an inline Catalog dict
    /// whose `/Pages` is also inline, so `prepare_for_optimization` selects
    /// `PageTreeRoot::DirectCatalog` — the one `push()` dispatch arm that had
    /// no covering test (unlike `PageTreeRoot::Indirect` above and
    /// `PageTreeRoot::Direct`, exercised through `direct_root_writer_tests.rs`).
    #[test]
    fn direct_catalog_root_dispatches_through_push_direct_root() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/compat/direct-root-adbe.pdf");
        let mut pdf = Pdf::open_mem_owned(std::fs::read(path).expect("fixture exists"))
            .expect("fixture opens");
        let prepared = crate::pages::repair::prepare_for_optimization(&mut pdf)
            .expect("prepare_for_optimization")
            .expect("page tree resolves");
        assert!(
            matches!(prepared.root, PageTreeRoot::DirectCatalog),
            "fixture must select the DirectCatalog dispatch arm: {:?}",
            prepared.root
        );

        push(&mut pdf, &prepared, true, false).expect("push over a direct Catalog root");
    }

    #[test]
    fn explicit_frames_cover_direct_indirect_and_non_pages_entries() {
        let mut pdf = Pdf::open_mem_owned(pdf_bytes(&[
            (1, b"<< /Type /Catalog /Pages 2 0 R >>"),
            (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            (3, b"<< /Type /Pages /Kids [4 0 R] /Count 1 >>"),
            (4, b"<< /Type /Page /MediaBox [0 0 612 792] >>"),
        ]))
        .unwrap();
        let mut key_ancestors = BTreeMap::new();
        let mut visited = BTreeSet::new();
        let root_handle = pdf.get_object_handle(ObjectRef::new(2, 0));
        push_internal(
            &mut pdf,
            root_handle,
            &mut key_ancestors,
            &mut visited,
            true,
            false,
        )
        .expect("indirect child Pages frame");

        let mut key_ancestors = BTreeMap::new();
        let indirect_pages = pdf.get_object_handle(ObjectRef::new(3, 0));
        let indirect_direct_frame =
            enter_direct_frame(&mut pdf, indirect_pages, &mut key_ancestors, true, false)
                .expect("an indirect Pages handle can exercise the direct-frame identity probe");
        assert!(indirect_direct_frame.is_some());

        let direct_root = ObjectHandle::dictionary(vec![
            (b"/Type".to_vec(), ObjectHandle::name(b"Pages".to_vec())),
            (
                b"/Kids".to_vec(),
                ObjectHandle::array(vec![
                    pdf.get_object_handle(ObjectRef::new(3, 0)),
                    ObjectHandle::dictionary(vec![
                        (b"/Type".to_vec(), ObjectHandle::name(b"Pages".to_vec())),
                        (
                            b"/Kids".to_vec(),
                            ObjectHandle::array(vec![pdf.get_object_handle(ObjectRef::new(4, 0))]),
                        ),
                    ]),
                ]),
            ),
        ]);
        let mut key_ancestors = BTreeMap::new();
        let mut visited = BTreeSet::new();
        push_direct_node(
            &mut pdf,
            &direct_root,
            &mut key_ancestors,
            &mut visited,
            true,
            false,
        )
        .expect("direct child Pages frame");

        let scalar = ObjectHandle::integer(7);
        let mut key_ancestors = BTreeMap::new();
        let mut visited = BTreeSet::new();
        push_direct_node(
            &mut pdf,
            &scalar,
            &mut key_ancestors,
            &mut visited,
            true,
            false,
        )
        .expect("non-Pages direct node is skipped");
        let mut key_ancestors = BTreeMap::new();
        let mut visited = BTreeSet::new();
        push_internal(
            &mut pdf,
            scalar,
            &mut key_ancestors,
            &mut visited,
            true,
            false,
        )
        .expect("a direct value is skipped by the indirect-frame identity guard");
        let catalog_handle = pdf.get_object_handle(ObjectRef::new(1, 0));
        push_internal(
            &mut pdf,
            catalog_handle,
            &mut key_ancestors,
            &mut visited,
            true,
            false,
        )
        .expect("non-Pages indirect node is skipped");
    }
}
