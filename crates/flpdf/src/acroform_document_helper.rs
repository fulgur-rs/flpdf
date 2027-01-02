//! High-level AcroForm document helper.
//!
//! qpdf correspondence: QPDFAcroFormDocumentHelper.cc responsibilities shared with overlay and signature modules.
//!
//! [`AcroFormDocumentHelper`] wraps a `&mut Pdf<R>` and exposes document-level
//! operations for interactive form fields. It builds on
//! [`crate::FormFieldObjectHelper`] for inherited value lookup. qpdf's
//! page-based AcroForm copy responsibilities use the canonical annotation
//! transform path in this module and its job consumers.

use crate::form_field_object_helper::{
    FormFieldObjectHelper, FORM_NODE_MAX_DEPTH, FORM_NODE_MAX_NAME_LENGTH,
};
use crate::object_handle::{ObjectHandle, ObjectHandleIdentity, ResourceConflicts};
use crate::page_object_helper::PageObjectHelper;
use crate::pdf_string::utf8_value;
use crate::qpdf_obj_gen::ObjGen;
use crate::resource_finder::ResourceFinder;
use crate::resource_replacer::{filter_resource_names_from_stream, ResourceRenames};
use crate::{Error, Matrix, ObjectRef, Pdf, Rectangle, Result, DEFAULT_MAX_ACROFORM_DEPTH};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::io::{Read, Seek};
use std::rc::Rc;

/// Per-call resource rename state produced while qpdf's AcroForm helper merges
/// a source `/DR` into the destination form resources.
///
/// This is the Rust counterpart of the `dr_map` passed from
/// `QPDFAcroFormDocumentHelper::transformAnnotations` into
/// `adjustAppearanceStream` (`libqpdf/QPDFAcroFormDocumentHelper.cc:615-696,
/// 699-1047`). It belongs to the AcroForm appearance/resource boundary rather
/// than to the overlay job orchestration.
#[derive(Debug, Default, Clone)]
pub(crate) struct DrMap {
    by_name: ResourceRenames,
}

impl DrMap {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }

    pub(crate) fn category(&self, category: &[u8]) -> Option<&BTreeMap<Vec<u8>, Vec<u8>>> {
        self.by_name.get(category)
    }

    pub(crate) fn renames(&self) -> &ResourceRenames {
        &self.by_name
    }

    pub(crate) fn categories(&self) -> impl Iterator<Item = &Vec<u8>> {
        self.by_name.keys()
    }

    pub(crate) fn insert_rename(&mut self, category: &[u8], old: Vec<u8>, new: Vec<u8>) {
        self.by_name
            .entry(category.to_vec())
            .or_default()
            .insert(old, new);
    }
}

#[cfg(test)]
impl DrMap {
    pub(crate) fn for_test(category: &[u8], old: &[u8], new: &[u8]) -> Self {
        let mut map = Self::new();
        map.insert_rename(category, old.to_vec(), new.to_vec());
        map
    }
}

/// qpdf tests directness with `QPDFObjGen::isIndirect`
/// (`include/qpdf/QPDFObjGen.hh:112-120`), which looks at the object number
/// alone. `ObjectHandle::object_ref` additionally requires the identity to
/// project onto a parser-valid `N G R` token, so it reports a raw indirect
/// generation as if it were a direct object. Use this for every
/// direct-vs-indirect decision in the analysis cache.
fn is_indirect_handle(handle: &ObjectHandle) -> bool {
    handle
        .qpdf_obj_gen()
        .is_some_and(|object_gen| object_gen.is_indirect())
}

/// qpdf's `QPDFObjectHandle::getObjGen` returns `(0, 0)` for a direct value
/// (`libqpdf/QPDFObjectHandle.cc:2564-2566`).
/// Use that same key at removal boundaries, where qpdf's `std::set<QPDFObjGen>`
/// can contain the direct-object bucket as well as raw indirect identities.
fn qpdf_obj_gen_for_removal(handle: &ObjectHandle) -> ObjGen {
    handle.qpdf_obj_gen().unwrap_or(ObjGen::new(0, 0))
}

/// The `/Kids` of a field's `/Parent`, empty unless both are present
/// (qpdf's `Array(field["/Parent"]["/Kids"])`).
fn parent_kids(field: &ObjectHandle) -> Result<Vec<ObjectHandle>> {
    let parent = field.try_get_key(b"/Parent")?;
    parent.try_dereference()?;
    if !parent.try_is_dictionary()? {
        return Ok(Vec::new());
    }
    let kids = parent.try_get_key(b"/Kids")?;
    kids.try_dereference()?;
    Ok(kids.try_as_array()?.unwrap_or_default())
}

/// Whether a field's `/Parent` lists the field among its `/Kids`.
fn parent_lists_field(field: &ObjectHandle) -> Result<bool> {
    Ok(parent_kids(field)?
        .iter()
        .any(|kid| kid.is_same_object_as(field)))
}

fn record_association(cache: &mut AcroFormCache, annotation: ObjectHandle, field: ObjectHandle) {
    let annotation_identity = annotation.identity_key();
    cache
        .annotation_handles
        .entry(annotation_identity.clone())
        .or_insert_with(|| annotation.clone());
    cache
        .annotation_to_field
        .insert(annotation_identity, field.clone());

    let field_identity = field.identity_key();
    cache
        .field_handles
        .entry(field_identity.clone())
        .or_insert_with(|| field.clone());
    let annotations = cache
        .field_to_annotations
        .entry(field_identity)
        .or_default();
    if !annotations
        .iter()
        .any(|candidate| candidate.is_same_object_as(&annotation))
    {
        annotations.push(annotation);
    }
}

// qpdf's traverseField (QPDFAcroFormDocumentHelper.cc:349-361) never drops an
// emptied name_to_fields bucket on rename -- only removeFormFields does that
// cleanup. Pruning it here anyway is required, not cosmetic: the collision
// check in add_and_rename_form_fields tests existing_names via key presence
// (name_to_fields.keys()), not qpdf's emptiness check
// (!getFieldsWithQualifiedName(name).empty(), :89). A stale empty key left
// behind by the literal qpdf behavior would poison that presence check and
// rename fields qpdf would leave alone. Do not remove this pruning to chase
// closer C++ literalism.
fn record_field_name(cache: &mut AcroFormCache, field: ObjectHandle, name: String) {
    let identity = field.identity_key();
    if let Some(old_name) = cache.field_to_name.insert(identity, name.clone()) {
        if old_name != name {
            let mut remove_name = false;
            if let Some(fields) = cache.name_to_fields.get_mut(&old_name) {
                fields.retain(|candidate| !candidate.is_same_object_as(&field));
                remove_name = fields.is_empty();
            } // cov:ignore: LLVM assigns the covered old-name map branch closing brace to a zero-hit region; the rename regression executes the branch
            if remove_name {
                cache.name_to_fields.remove(&old_name);
            }
        } // cov:ignore: LLVM assigns the covered old-name change branch closing brace to a zero-hit region; the rename regression executes the branch
    }

    let fields = cache.name_to_fields.entry(name).or_default();
    if !fields
        .iter()
        .any(|candidate| candidate.is_same_object_as(&field))
    {
        fields.push(field);
    }
}

/// Effective metadata for one AcroForm field-tree node.
///
/// Values are retained as live handles from the current node plus inherited
/// field-tree state. `/DA`, `/Q`, and `/MaxLen` may inherit from `/AcroForm`
/// defaults.
#[derive(Debug, Clone)]
pub struct AcroFormFieldInfo {
    /// The field dictionary object.
    pub object_ref: ObjectRef,
    /// Direct `/T` partial name bytes, when present.
    pub partial_name: Option<Vec<u8>>,
    /// Dot-joined field name path reconstructed from ancestor `/T` entries.
    pub full_name: String,
    /// Effective `/FT` field type.
    pub field_type: Option<Vec<u8>>,
    /// Effective `/V` field value.
    pub value: Option<ObjectHandle>,
    /// Effective `/DV` default field value.
    pub default_value: Option<ObjectHandle>,
    /// Effective `/Ff` field flags.
    pub field_flags: Option<i64>,
    /// Effective `/DA` default appearance.
    pub default_appearance: Option<ObjectHandle>,
    /// Effective `/Q` quadding value.
    pub quadding: Option<i64>,
    /// Effective `/MaxLen` text-field maximum length.
    pub max_len: Option<i64>,
}

#[derive(Debug, Clone, Default)]
struct FieldInheritance {
    full_name: String,
    field_type: Option<Vec<u8>>,
    value: Option<ObjectHandle>,
    default_value: Option<ObjectHandle>,
    field_flags: Option<i64>,
    default_appearance: Option<ObjectHandle>,
    quadding: Option<i64>,
    max_len: Option<i64>,
}

/// The live association cache built by qpdf's
/// `QPDFAcroFormDocumentHelper::analyze`.
///
/// The maps are keyed by [`ObjectHandleIdentity`] rather than by a
/// independent value snapshot or by [`ObjectRef`]. This preserves qpdf's shared
/// object identity for both indirect fields and direct page annotations. The
/// handle maps retain the canonical values needed to project the cache to
/// legacy ref-valued APIs.
#[derive(Default)]
pub(crate) struct AcroFormCache {
    annotation_to_field: HashMap<ObjectHandleIdentity, ObjectHandle>,
    annotation_handles: HashMap<ObjectHandleIdentity, ObjectHandle>,
    field_to_annotations: HashMap<ObjectHandleIdentity, Vec<ObjectHandle>>,
    field_handles: HashMap<ObjectHandleIdentity, ObjectHandle>,
    direct_orphan_field: Option<ObjectHandle>,
    field_to_name: HashMap<ObjectHandleIdentity, String>,
    name_to_fields: BTreeMap<String, Vec<ObjectHandle>>,
    /// qpdf's `AcroForm::bad_fields_` (`libqpdf/qpdf/AcroForm.hh:327`).
    bad_fields: BTreeSet<ObjGen>,
    /// qpdf's `AcroForm::unnamed_fields_` (`libqpdf/qpdf/AcroForm.hh:328`).
    unnamed_fields: BTreeSet<ObjGen>,
}

/// The objects produced by qpdf's
/// `QPDFAcroFormDocumentHelper::transformAnnotations`
/// (`libqpdf/QPDFAcroFormDocumentHelper.cc:699-1014`).
///
/// `old_field_objgens` identifies source top-level fields that must be
/// removed before the transformed copies are installed, matching qpdf's own
/// out-parameter type (`std::set<QPDFObjGen>`,
/// `include/qpdf/QPDFAcroFormDocumentHelper.hh:187-194`). `new_fields`
/// contains the copied top-level fields that the caller adds to the
/// destination AcroForm. The annotation vector is kept separate because qpdf
/// installs it on the page independently of the field-tree update.
#[derive(Debug, Default)]
pub struct AnnotationTransformResult {
    /// Newly copied and transformed annotation handles to append to a page.
    pub new_annotations: Vec<ObjectHandle>,
    /// Newly copied top-level field handles to register in the destination
    /// AcroForm field tree.
    pub new_fields: Vec<ObjectHandle>,
    /// Source top-level field identities in qpdf's raw `QPDFObjGen` domain.
    pub(crate) old_field_objgens: BTreeSet<ObjGen>,
}

#[derive(Clone, Debug, Default)]
struct AcroFormDefaults {
    default_appearance: Vec<u8>,
    quadding: i64,
    resources: Option<ObjectHandle>,
    /// Source-side `/NeedAppearances`, propagated when qpdf lazily initializes
    /// the destination `/DR` during a foreign field copy.
    need_appearances: bool,
}

#[derive(Clone, Debug)]
struct InheritedFieldOverrides {
    override_da: bool,
    source_default_da: Vec<u8>,
    override_q: bool,
    source_default_q: i64,
}

struct ForeignResourcePlan {
    destination_resources: ObjectHandle,
    renames: ResourceRenames,
}

/// High-level helper for a document's `/AcroForm`.
///
/// Construct with [`AcroFormDocumentHelper::new`] or [`Pdf::acroform`]. The
/// helper eagerly analyzes once per source `Pdf`, matching qpdf's
/// `Job::get_afdh_for_qpdf` memoization (`QPDFJob.cc:1847-1856`), and
/// lazily reuses that association cache on later facades. The cache retains
/// live [`ObjectHandle`] identities, so association consumers do not fall
/// back to stale materialized objects. Call [`Self::invalidate_cache`] after
/// manually changing the field tree, AcroForm dictionary, or page
/// annotations, matching qpdf's cache contract.
///
/// For a runnable walkthrough see `examples/list_form_fields.rs`.
pub struct AcroFormDocumentHelper<'a, R: Read + Seek + 'static> {
    pdf: &'a mut Pdf<R>,
    cache: Rc<RefCell<Option<AcroFormCache>>>,
}

const TRAVERSE_FIELD_STACK_RED_ZONE: usize = 64 * 1024;
const TRAVERSE_FIELD_STACK_GROWTH_SIZE: usize = 1024 * 1024;
impl<'a, R: Read + Seek> AcroFormDocumentHelper<'a, R> {
    /// Create the helper as qpdf's `QPDFAcroFormDocumentHelper::get` does.
    ///
    /// flpdf builds a new helper on each call where qpdf returns one cached
    /// per document; the helper reads the same document either way.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Internal`] when inspection
    /// mode is on (see [`crate::global::options::set_inspection_mode`]), or
    /// when [`Self::new`] fails.
    pub fn get(pdf: &'a mut Pdf<R>) -> Result<Self> {
        crate::global::Options::no_inspection()?;
        Self::new(pdf)
    }

    /// Create a new helper borrowing `pdf` mutably and eagerly build qpdf's
    /// annotation/field cache.
    ///
    /// qpdf's `QPDFAcroFormDocumentHelper` constructor calls `analyze()`
    /// before returning (`QPDFAcroFormDocumentHelper.cc:14-21`) so callers
    /// observe a stable snapshot until [`Self::invalidate_cache`] is called.
    /// Rust exposes the same fallible boundary as `Result` because lazy
    /// resolver and page-walk failures cannot be represented by an infallible
    /// constructor without a compatibility sentinel or panic.
    pub fn new(pdf: &'a mut Pdf<R>) -> Result<Self> {
        let cache = Rc::clone(&pdf.acroform_cache);
        let mut helper = Self { pdf, cache };
        helper.analyze()?;
        Ok(helper)
    }

    /// Create a helper whose cache contains only the `/AcroForm` field tree.
    ///
    /// The page-selection merge uses this for its transient, freshly copied
    /// target while it is still replaying repeated and foreign page
    /// annotations. qpdf constructs its source-document helpers before those
    /// copy events (`QPDFJob.cc:2517-2584`), so running the orphan-widget page
    /// scan against that incomplete target would report a warning for a
    /// repeated annotation that qpdf has not associated yet. This is an
    /// internal construction boundary, not an alternate public compatibility
    /// route; [`Self::new`] remains the qpdf `analyze()` constructor for
    /// complete documents.
    pub(crate) fn new_for_field_tree(pdf: &'a mut Pdf<R>) -> Result<Self> {
        let cache = Rc::new(RefCell::new(None));
        let mut helper = Self { pdf, cache };
        *helper.cache.borrow_mut() = Some(helper.analyze_field_tree()?.unwrap_or_default());
        Ok(helper)
    }

    /// Invalidate the cached field/annotation associations.
    ///
    /// This mirrors `QPDFAcroFormDocumentHelper::invalidateCache`
    /// (`include/qpdf/QPDFAcroFormDocumentHelper.hh:72-78`). It is required
    /// after external mutation of `/AcroForm`, the field tree, or page
    /// annotations when the mutation can change their association.
    pub fn invalidate_cache(&mut self) {
        *self.cache.borrow_mut() = None;
    }

    /// Return all field-tree object refs in preorder.
    ///
    /// Missing `/AcroForm` or missing/malformed `/Fields` returns an empty list.
    /// Cycles are ignored after the first visit.
    ///
    /// # Errors
    ///
    /// - [`Error::System`] when the catalog does not resolve to a dictionary.
    /// - [`Error::Unsupported`] when a field-tree node is not a dictionary,
    ///   when an indirect `/AcroForm` reference does not resolve to a
    ///   dictionary, or when the field-tree depth limit is exceeded. A direct
    ///   non-dictionary `/AcroForm` value is ignored, not rejected.
    /// - Any error from canonical ObjectHandle resolution.
    pub fn fields(&mut self) -> Result<Vec<ObjectRef>> {
        let Some(acroform) = self.acroform_dict()? else {
            return Ok(Vec::new());
        };
        let Some(fields) = resolve_array_value(acroform.try_get_key(b"/Fields")?)? else {
            return Ok(Vec::new());
        };

        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        for item in fields {
            if let Some(field_ref) = item.object_ref() {
                self.walk_field_tree(field_ref, &mut seen, &mut out)?;
            }
        }
        Ok(out)
    }

    /// Return all field-tree nodes with effective inherited metadata.
    ///
    /// Missing `/AcroForm` or missing/malformed `/Fields` returns an empty
    /// list. Cycles are ignored after the first visit.
    ///
    /// # Errors
    ///
    /// - [`Error::System`] when the catalog does not resolve to a dictionary.
    /// - [`Error::Unsupported`] when a field-tree node is not a dictionary,
    ///   when an indirect `/AcroForm` reference does not resolve to a
    ///   dictionary, or when the field-tree depth limit is exceeded. A direct
    ///   non-dictionary `/AcroForm` value is ignored, not rejected.
    /// - Any error from canonical ObjectHandle resolution.
    pub fn field_infos(&mut self) -> Result<Vec<AcroFormFieldInfo>> {
        let Some(acroform) = self.acroform_dict()? else {
            return Ok(Vec::new());
        };
        let Some(fields) = resolve_array_value(acroform.try_get_key(b"/Fields")?)? else {
            return Ok(Vec::new());
        };

        let default_appearance = deref_leaf_handle(acroform.try_get_key(b"/DA")?)?;
        let quadding = inherited_integer(&acroform, b"/Q")?;
        let max_len = inherited_integer(&acroform, b"/MaxLen")?;
        let inherited = FieldInheritance {
            default_appearance,
            quadding,
            max_len,
            ..FieldInheritance::default()
        };

        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        for item in fields {
            if let Some(field_ref) = item.object_ref() {
                self.walk_field_info_tree(field_ref, inherited.clone(), &mut seen, &mut out, 0)?;
            }
        }
        Ok(out)
    }

    /// Build the qpdf `analyze()` annotation→field map: for every widget
    /// annotation reachable from `/AcroForm/Fields` (recursively via
    /// `/Kids`), the field dictionary that owns it, plus every widget
    /// annotation on any page not reachable that way, self-mapped as its own
    /// field (the "orphan widget" fallback).
    ///
    /// Mirrors `QPDFAcroFormDocumentHelper::analyze`
    /// (`libqpdf/QPDFAcroFormDocumentHelper.cc:235-286`), specifically the
    /// `annotation_to_field` half of its cache. The same analysis also fills
    /// qpdf's reverse annotation and qualified-name indexes for later
    /// consumers.
    ///
    /// qpdf caches this on the helper instance (`Members::cache_valid`) so
    /// repeated per-widget lookups are O(1) amortized. This method is the
    /// ref-valued projection for existing callers; crate consumers use the
    /// canonical handle cache directly.
    ///
    /// Returns an empty map when the catalog `/AcroForm` is absent, is not a
    /// dictionary, or carries no `/Fields` key — in which case qpdf's
    /// `analyze` returns before its page `/Annots` orphan-widget pass, so
    /// that pass is skipped here too. A present-but-non-array `/Fields` is
    /// treated as empty (qpdf warns and uses an empty array), but the orphan
    /// pass below still runs in that case.
    ///
    /// # Errors
    ///
    /// - Any error while resolving the live object graph or enumerating pages.
    pub fn annotation_to_field_map(&mut self) -> Result<BTreeMap<ObjectRef, ObjectRef>> {
        Ok(self
            .canonical_annotation_to_field_handles()?
            .into_iter()
            .filter_map(|(annotation, field)| Some((annotation.object_ref()?, field.object_ref()?)))
            .collect())
    }

    /// Return the field that owns `annot_ref`, mirroring
    /// `QPDFAcroFormDocumentHelper::getFieldForAnnotation`
    /// (`libqpdf/QPDFAcroFormDocumentHelper.cc:218-232`).
    ///
    /// Returns `Ok(None)` immediately, without building
    /// [`Self::annotation_to_field_map`], when `annot_ref` does not resolve
    /// to a dictionary with `/Subtype /Widget`
    /// (`QPDFObjectHandle::isDictionaryOfType("", "/Widget")`).
    ///
    /// For repeated per-widget lookups (e.g. enumerating every widget on a
    /// page or in a document), prefer building
    /// [`Self::annotation_to_field_map`] once — see its doc for why a
    /// per-widget call to this method would be O(n²) instead of qpdf's
    /// cached O(1) amortized.
    ///
    /// # Errors
    ///
    /// Propagates [`Self::annotation_to_field_map`]'s errors.
    pub fn get_field_for_annotation(&mut self, annot_ref: ObjectRef) -> Result<Option<ObjectRef>> {
        let annotation = self.pdf.get_object_handle(annot_ref);
        Ok(self
            .canonical_field_for_annotation(annotation)?
            .and_then(|field| field.object_ref()))
    }

    /// Return qpdf's terminal form fields as live object handles in
    /// `QPDFObjGen` order.
    ///
    /// This is the handle-native counterpart of
    /// `QPDFAcroFormDocumentHelper::getFormFields`
    /// (`libqpdf/QPDFAcroFormDocumentHelper.cc:163-171`). The result contains
    /// only fields represented by the canonical `field_to_annotations` cache:
    /// intermediate field-tree nodes are omitted, while orphan Widgets found
    /// on pages are included as self-associated fields by the helper's
    /// qpdf-compatible analysis pass. A direct orphan Widget has qpdf's
    /// `QPDFObjGen(0, 0)` identity; matching qpdf's `QPDF::getObject(0, 0)`
    /// projection, it appears as one null field handle and is retrievable
    /// through [`Self::get_annotations_for_field`].
    /// Handles remain attached to the document's canonical object registry, so
    /// mutations through a returned handle are visible to later consumers.
    pub fn get_form_fields(&mut self) -> Result<Vec<ObjectHandle>> {
        self.analyze()?;
        let has_direct_orphan = {
            let cache = self.cache.borrow();
            cache
                .as_ref()
                .expect("analyze always installs an AcroForm cache")
                .direct_orphan_field
                .is_some()
        };
        let mut fields: Vec<_> = self.form_field_handles_raw()?.into_values().collect();
        if has_direct_orphan {
            // The qpdf map key for every direct object is QPDFObjGen(0, 0),
            // which sorts before all indirect field keys and is materialized
            // by QPDF::getObject(0, 0) as a null helper.
            fields.insert(0, ObjectHandle::null());
        }
        Ok(fields)
    }

    /// Return the live Widget annotation handles associated with a terminal
    /// field, preserving qpdf's field-tree traversal order.
    ///
    /// This mirrors `QPDFAcroFormDocumentHelper::getAnnotationsForField`
    /// (`libqpdf/QPDFAcroFormDocumentHelper.cc:186-195`). An unknown field
    /// returns an empty vector, matching qpdf's map lookup. A null handle from
    /// [`Self::get_form_fields`] selects the `QPDFObjGen(0, 0)` bucket used for
    /// direct orphan Widgets.
    pub fn get_annotations_for_field(&mut self, field: ObjectHandle) -> Result<Vec<ObjectHandle>> {
        self.analyze()?;
        if field.object_ref().is_none() && field.is_null() {
            let cache = self.cache.borrow();
            return Ok(cache
                .as_ref()
                .expect("analyze always installs an AcroForm cache")
                .direct_orphan_field
                .iter()
                .cloned()
                .collect());
        }
        field.try_dereference()?;
        let cache = self.cache.borrow();
        Ok(cache
            .as_ref()
            .expect("analyze always installs an AcroForm cache")
            .field_to_annotations
            .get(&field.identity_key())
            .cloned()
            .unwrap_or_default())
    }

    /// Return the Widget annotations listed by a raw page handle, preserving
    /// their live identities for qpdf-shaped consumers.
    ///
    /// This is the Rust counterpart of
    /// `QPDFAcroFormDocumentHelper::getWidgetAnnotationsForPage(QPDFPageObjectHelper)`,
    /// which delegates to `QPDFPageObjectHelper::getAnnotations("Widget")`
    /// (`libqpdf/QPDFAcroFormDocumentHelper.cc:197-201`).
    pub fn get_widget_annotations_for_page(
        &mut self,
        page_handle: ObjectHandle,
    ) -> Result<Vec<ObjectHandle>> {
        let mut page = PageObjectHelper::from_object_handle(page_handle, self.pdf);
        page.get_annotation_handles(Some(b"Widget"))
    }

    /// Return the top-level form fields associated with Widget annotations
    /// listed by a raw page handle, preserving first-Widget order.
    ///
    /// This mirrors `QPDFAcroFormDocumentHelper::getFormFieldsForPage`
    /// (`libqpdf/QPDFAcroFormDocumentHelper.cc:204-216`). qpdf resolves each
    /// Widget to its top-level field, deduplicates by `QPDFObjGen`, and
    /// returns dictionary fields in page annotation order. Keeping raw
    /// identities here avoids requiring the page or field to project to an
    /// `ObjectRef`.
    pub fn get_form_fields_for_page(
        &mut self,
        page_handle: ObjectHandle,
    ) -> Result<Vec<ObjectHandle>> {
        self.analyze()?;
        let widgets = self.get_widget_annotations_for_page(page_handle)?;
        self.get_form_fields_for_widget_annotations(&widgets)
    }

    /// Resolve an already ordered page Widget list to qpdf's top-level fields.
    ///
    /// The page-subset caller also needs the raw Widget handles for its
    /// existing `/P` cleanup, so it shares the single `getWidgetAnnotations`
    /// traversal with this field mapping.
    pub(crate) fn get_form_fields_for_widget_annotations(
        &mut self,
        widgets: &[ObjectHandle],
    ) -> Result<Vec<ObjectHandle>> {
        self.analyze()?;
        let mut seen = BTreeSet::<ObjGen>::new();
        let mut fields = Vec::new();

        for widget in widgets {
            let field = self.get_field_for_annotation_handle(widget.clone())?;
            // qpdf's getTopLevelField calls getKeyIfDict on the associated
            // field. A null association therefore remains null without a
            // dictionary type warning and is filtered out below.
            if field.try_is_null()? {
                continue;
            }
            let mut form_field = FormFieldObjectHelper::from_object_handle(field, self.pdf);
            let (top_level, _) = form_field.get_top_level_field()?;
            if seen.insert(top_level.get_obj_gen()) && top_level.try_is_dictionary()? {
                fields.push(top_level);
            }
        }

        Ok(fields)
    }

    /// Return the live field handle associated with a Widget annotation.
    ///
    /// A missing association returns qpdf's null helper, matching
    /// `QPDFAcroFormDocumentHelper::getFieldForAnnotation` for a Widget that
    /// cannot be associated with a field. The analysis itself supplies qpdf's
    /// orphan-Widget self-association when possible.
    pub fn get_field_for_annotation_handle(
        &mut self,
        annotation: ObjectHandle,
    ) -> Result<ObjectHandle> {
        Ok(self
            .canonical_field_for_annotation(annotation)?
            .unwrap_or_else(ObjectHandle::null))
    }

    /// Build the qpdf `analyze()` associations while retaining live canonical
    /// [`ObjectHandle`] identity for both indirect and direct annotations.
    ///
    /// The public ref-valued [`Self::annotation_to_field_map`] method is kept
    /// for existing callers, but it is now a projection of this route. This
    /// is important for qpdf parity: `QPDFObjectHandle::replaceKey` mutates a
    /// shared object allocation, so a later helper lookup must not consult a
    /// stale `Object` materialization of the same object.
    pub(crate) fn canonical_annotation_to_field_handles(
        &mut self,
    ) -> Result<Vec<(ObjectHandle, ObjectHandle)>> {
        self.analyze()?;
        let cache = self.cache.borrow();
        let cache = cache
            .as_ref()
            .expect("analyze always installs an AcroForm cache");
        let mut associations: Vec<_> = cache
            .annotation_to_field
            .iter()
            .filter_map(|(identity, field)| {
                cache
                    .annotation_handles
                    .get(identity)
                    .map(|annotation| (annotation.clone(), field.clone()))
            })
            .collect();
        associations.sort_by_key(|(annotation, _)| annotation.object_ref());
        Ok(associations)
    }

    fn analyze(&mut self) -> Result<()> {
        if self.cache.borrow().is_some() {
            return Ok(());
        }

        let Some(mut cache) = self.analyze_field_tree()? else {
            // qpdf returns before both field traversal and the orphan-widget
            // fallback when there is no dictionary `/AcroForm` or no
            // `/Fields` key at all.
            *self.cache.borrow_mut() = Some(AcroFormCache::default());
            return Ok(());
        };
        // qpdf's orphan-widget fallback walks the raw page handles through
        // `QPDFPageDocumentHelper::getAllPages` and associates each
        // otherwise-unreachable Widget with itself. qpdf's `analyze()` obtains
        // the Catalog through `QPDF::getRoot` before scanning all pages
        // (`QPDFAcroFormDocumentHelper.cc:235-286`); use the same
        // direct-or-indirect root gate here. Invalid root shapes retain the
        // existing no-op analysis behavior.
        let pages = match self.pdf.root_handle() {
            Ok(root) => Some(root.try_get_key(b"/Pages")?),
            Err(_) => None, // cov:ignore: analyze_field_tree returns before this fallback for the same invalid root
        };
        if let Some(pages) = pages {
            // `QPDF::getAllPages` only enters its page walk when `/Pages`
            // has `/Kids`; `try_has_key` also preserves qpdf's type warning
            // and empty-result behavior for a non-dictionary `/Pages` value.
            if pages.try_has_key(b"/Kids")? {
                let page_handles = crate::PageDocumentHelper::new(self.pdf).get_all_pages()?;
                for page_handle in page_handles {
                    let widgets = {
                        let mut page = PageObjectHelper::from_object_handle(page_handle, self.pdf);
                        page.get_annotation_handles(Some(b"Widget"))?
                    };
                    for annotation in widgets {
                        annotation.try_dereference()?;
                        let identity = annotation.identity_key();
                        let already_associated = if !is_indirect_handle(&annotation) {
                            // qpdf indexes direct objects by QPDFObjGen(0, 0),
                            // so distinct direct orphan Widgets share one
                            // association bucket. Test directness the way
                            // qpdf does -- `QPDFObjGen::isIndirect` -- so a
                            // raw indirect identity outside the `ObjectRef`
                            // projection keeps its own bucket.
                            cache.direct_orphan_field.is_some()
                        } else {
                            cache.annotation_to_field.contains_key(&identity)
                        };
                        if !already_associated {
                            annotation.warn_if_possible(
                                "this widget annotation is not reachable from /AcroForm in the document catalog",
                            )?;
                            if !is_indirect_handle(&annotation) {
                                cache.direct_orphan_field = Some(annotation.clone());
                            }
                            record_association(&mut cache, annotation.clone(), annotation);
                        }
                    }
                }
            }
        }

        *self.cache.borrow_mut() = Some(cache);
        Ok(())
    }

    /// Build the field/annotation associations reachable from `/Fields`.
    ///
    /// The page-based orphan pass is deliberately kept in [`Self::analyze`]
    /// because it belongs to qpdf's complete-document constructor, while the
    /// page-selection merge needs this field-tree portion before its copied
    /// pages have reached their final association state.
    fn analyze_field_tree(&mut self) -> Result<Option<AcroFormCache>> {
        let mut cache = AcroFormCache::default();
        let Some(acroform) = self.canonical_acroform()? else {
            return Ok(None);
        };
        // Mirrors qpdf's combined `acroform.isDictionary() && acroform.hasKey("/Fields")`
        // guard (`QPDFAcroFormDocumentHelper.cc:241-243`): an `/AcroForm` dictionary
        // without a `/Fields` key skips both the field traversal and the
        // orphan-widget fallback below, not just the traversal.
        if !acroform.try_has_key(b"/Fields")? {
            return Ok(None);
        }

        let fields = acroform.try_get_key(b"/Fields")?;
        if let Some(fields) = fields.try_as_array()? {
            for field in fields {
                self.traverse_field_handles(field, None, 0, &mut cache)?;
            }
        } else {
            // qpdf replaces a malformed /Fields value with an empty array
            // after warning through the live /AcroForm object
            // (`QPDFAcroFormDocumentHelper.cc:246-250`). Keep the warning at
            // this canonical analysis boundary so every consumer observes it.
            acroform.warn_if_possible(
                "/Fields key of /AcroForm dictionary is not an array; ignoring",
            )?;
        }
        Ok(Some(cache))
    }

    fn form_field_handles_raw(&mut self) -> Result<BTreeMap<ObjGen, ObjectHandle>> {
        self.analyze()?;
        let cache = self.cache.borrow();
        let cache = cache
            .as_ref()
            .expect("analyze always installs an AcroForm cache");
        let mut fields = BTreeMap::new();
        for identity in cache.field_to_annotations.keys() {
            if let Some(field) = cache.field_handles.get(identity) {
                let Some(object_gen) = field
                    .qpdf_obj_gen()
                    .filter(|object_gen| object_gen.is_indirect())
                else {
                    continue;
                };
                fields.entry(object_gen).or_insert_with(|| field.clone());
            }
        }
        Ok(fields)
    }

    /// Return the field references with the given fully qualified name.
    ///
    /// This mirrors `QPDFAcroFormDocumentHelper::getFieldsWithQualifiedName`
    /// (`libqpdf/QPDFAcroFormDocumentHelper.cc:173-183`). The result is
    /// derived from the live-handle cache, so a name changed through
    /// [`Self::set_form_field_name`] is reflected without rebuilding the
    /// document graph.
    pub fn get_fields_with_qualified_name(&mut self, name: &str) -> Result<BTreeSet<ObjectRef>> {
        self.analyze()?;
        let cache = self.cache.borrow();
        Ok(cache
            .as_ref()
            .expect("analyze always installs an AcroForm cache")
            .name_to_fields
            .get(name)
            .into_iter()
            .flatten()
            .filter_map(ObjectHandle::object_ref)
            .collect())
    }

    /// Set a field's partial name by reference, then update the warm
    /// qualified-name cache.
    ///
    /// This convenience form resolves the `ObjectRef` in this `Pdf` and
    /// delegates to [`Self::set_form_field_name_from_handle`].
    pub fn set_form_field_name(&mut self, field_ref: ObjectRef, name: &str) -> Result<()> {
        let field = self.pdf.get_object_handle(field_ref);
        self.set_form_field_name_from_handle(field, name)
    }

    /// Set a field's partial name from a live handle, then traverse that same
    /// handle to update the AcroForm association and name caches.
    ///
    /// This mirrors qpdf's public
    /// `QPDFAcroFormDocumentHelper::setFormFieldName`
    /// (`include/qpdf/QPDFAcroFormDocumentHelper.hh:108`,
    /// `libqpdf/QPDFAcroFormDocumentHelper.cc:153-160`). The `/T` mutation
    /// uses [`FormFieldObjectHelper::set_field_attribute_string`] before
    /// cache traversal. Direct handles are mutated, then warned and ignored
    /// by the cache traversal, matching qpdf's `traverseField`.
    pub fn set_form_field_name_from_handle(
        &mut self,
        field: ObjectHandle,
        name: &str,
    ) -> Result<()> {
        {
            let mut field_helper =
                FormFieldObjectHelper::from_object_handle(field.clone(), self.pdf);
            field_helper.set_field_attribute_string(b"/T", name)?;
        }
        // qpdf 12.4.4 traverses the renamed field with its /Parent as the
        // parent (`QPDFAcroFormDocumentHelper.cc:216-220`).
        let parent = field.try_get_key(b"/Parent")?;
        self.update_cached_field(field, Some(parent))
    }

    /// Disable digital signature fields, mirroring
    /// `QPDFAcroFormDocumentHelper::disableDigitalSignatures`
    /// (`libqpdf/QPDFAcroFormDocumentHelper.cc:419-439`).
    ///
    /// The document-level `/Perms` and `/SigFlags` mutation is delegated to
    /// [`Pdf::remove_security_restrictions`]. This helper then enumerates the
    /// cached qpdf form fields, removes `/FT`, `/V`, `/SV`, and `/Lock` from
    /// fields whose inherited type is `/Sig`, and removes those field
    /// references from the top-level `/Fields` array. A signature dictionary
    /// is not deleted eagerly; the writer's reachability pass drops it only
    /// when no other reference, such as catalog `/DSS`, keeps it alive.
    ///
    /// The qpdf helper returns `void`; this Rust port returns `Result<()>` only
    /// to propagate errors, and the CLI emits no diagnostic from it (qpdf's
    /// `--remove-restrictions` is silent).
    ///
    /// # Errors
    ///
    /// Propagates errors from the document mutation, AcroForm analysis, field
    /// type resolution, live-handle mutation, and field-array update.
    pub fn disable_digital_signatures(&mut self) -> Result<()> {
        self.pdf.remove_security_restrictions()?;
        let form_fields = self.form_field_handles_raw()?;
        let mut to_remove = BTreeSet::new();

        for (field_object_gen, field) in form_fields {
            let field_type = {
                let mut helper = FormFieldObjectHelper::from_object_handle(field.clone(), self.pdf);
                helper.get_field_type()?
            };
            if field_type.as_deref() != Some(b"/Sig") {
                continue;
            }

            // qpdf records every /Sig form field before removing keys. A
            // non-terminal inherited /Sig field can therefore remain in the
            // field tree when it has no signature keys of its own.
            to_remove.insert(field_object_gen);

            // qpdf's removeKey erases raw entries unconditionally, including
            // entries whose stored value is null. Do not use hasKey here,
            // because QPDF_Dictionary::hasKey intentionally collapses null.
            let entries = field.try_as_dictionary()?;
            for key in [b"/FT".as_slice(), b"/V", b"/SV", b"/Lock"] {
                let present = entries
                    .as_ref()
                    .is_some_and(|entries| entries.keys().any(|entry| entry.as_slice() == key));
                if present {
                    field.remove_key(key)?;
                }
            }
        }

        self.remove_form_fields(&to_remove)?;
        Ok(())
    }

    fn remove_cached_fields(&mut self, to_remove: &BTreeSet<ObjGen>) {
        let mut cache_store = self.cache.borrow_mut();
        let Some(cache) = cache_store.as_mut() else {
            return;
        };

        let mut removed = Vec::<ObjectHandleIdentity>::new();
        for field in cache
            .field_handles
            .values()
            .chain(cache.name_to_fields.values().flatten())
        {
            if to_remove.contains(&qpdf_obj_gen_for_removal(field)) {
                let identity = field.identity_key();
                if !removed.iter().any(|candidate| candidate == &identity) {
                    removed.push(identity);
                }
            }
        }
        if removed.is_empty() {
            return;
        }

        // qpdf's removeFormFields walks the forward association list, not the
        // reverse map. The forward list can be stale after a warm-cache
        // reassociation, and that stale entry is intentionally observable in
        // the cache cleanup semantics (QPDFAcroFormDocumentHelper.cc:124-131).
        let mut annotation_ids = Vec::new();
        for field in &removed {
            if let Some(annotations) = cache.field_to_annotations.remove(field) {
                annotation_ids.extend(
                    annotations
                        .into_iter()
                        .map(|annotation| annotation.identity_key()),
                );
            } // cov:ignore: successful association branch closing brace has no llvm-cov region
        }
        for annotation in annotation_ids {
            cache.annotation_to_field.remove(&annotation);
            cache.annotation_handles.remove(&annotation);
        }
        cache
            .field_handles
            .retain(|field, _| !removed.contains(field));
        cache
            .field_to_name
            .retain(|field, _| !removed.contains(field));
        cache.name_to_fields.retain(|_, fields| {
            fields.retain(|field| !removed.contains(&field.identity_key()));
            !fields.is_empty()
        });
    }

    /// Remove selected top-level fields from the live `/AcroForm /Fields`
    /// array, mirroring qpdf's `removeFormFields`
    /// (`libqpdf/QPDFAcroFormDocumentHelper.cc:112-151`).
    ///
    /// The qpdf helper returns `void`; this Rust helper returns `Result<()>`
    /// only to propagate live-handle errors. The array handle is mutated in
    /// place. This preserves an indirect `/Fields` holder and keeps a direct
    /// array nested in an indirect `/AcroForm` object live.
    pub fn remove_form_fields(&mut self, to_remove: &BTreeSet<ObjGen>) -> Result<()> {
        let Some(acroform) = self.canonical_acroform()? else {
            return Ok(());
        };
        let fields = acroform.try_get_key(b"/Fields")?;
        let Some(items) = fields.try_as_array()? else {
            return Ok(());
        };

        let indexes: Vec<usize> = items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                to_remove
                    .contains(&qpdf_obj_gen_for_removal(item))
                    .then_some(index)
            })
            .collect();
        self.remove_cached_fields(to_remove);
        if indexes.is_empty() {
            return Ok(());
        }

        for index in indexes.iter().rev().copied() {
            fields.erase_array_item(index)?;
        }
        Ok(())
    }

    /// Copy annotations into fresh indirect objects and transform their
    /// rectangles, mirroring qpdf's same-document annotation route.
    ///
    /// This path covers same-document field-tree and appearance-stream
    /// copying; the page-level facade calls it through the canonical helper.
    #[allow(clippy::mutable_key_type)]
    pub fn transform_annotations(
        &mut self,
        old_annots: ObjectHandle,
        cm: Matrix,
    ) -> Result<AnnotationTransformResult> {
        self.transform_annotations_for_page(old_annots, cm, None)
    }

    /// qpdf 12.4.3 `AcroForm::transformAnnotations` with its `new_page`
    /// argument: a copied annotation that has `/P` is pointed at `new_page`
    /// (`libqpdf/QPDFAcroFormDocumentHelper.cc:862-871,1166-1168`).
    #[allow(clippy::mutable_key_type)]
    fn transform_annotations_for_page(
        &mut self,
        old_annots: ObjectHandle,
        cm: Matrix,
        new_page: Option<&ObjectHandle>,
    ) -> Result<AnnotationTransformResult> {
        let mut transformed = AnnotationTransformResult::default();
        let mut orig_to_copy = HashMap::<ObjectHandleIdentity, ObjectHandle>::new();
        let mut copied_field_trees = HashSet::<ObjectHandleIdentity>::new();
        let mut added_new_fields = BTreeSet::new();
        let Some(annotations) = old_annots.try_as_array()? else {
            return Ok(transformed);
        };

        for annotation in annotations {
            annotation.try_dereference()?;
            if annotation.as_stream_dict().is_some() {
                annotation.warn_if_possible("ignoring annotation that's a stream")?;
                continue;
            }

            if let Some(field) = self.canonical_field_for_annotation(annotation.clone())? {
                let top_field = self.canonical_top_level_field(field.clone())?;
                transformed
                    .old_field_objgens
                    .insert(qpdf_obj_gen_for_removal(&top_field));
                if copied_field_trees.insert(top_field.identity_key()) {
                    let copied_top = self.copy_field_tree(&top_field, &mut orig_to_copy)?;
                    if let Some(copied_ref) = copied_top.object_ref() {
                        if added_new_fields.insert(copied_ref) {
                            transformed.new_fields.push(copied_top);
                        }
                        // cov:ignore-start: inner-if closing braces are llvm-cov region artifacts; insertion path is exercised above.
                    }
                }
                // cov:ignore-end
                // The field walk normally copied this already. This lookup
                // also covers a merged field whose widget is the top node.
                let _ = self.copy_transform_object(&field, &mut orig_to_copy)?;
            }

            let copied = self
                .copy_transform_object(&annotation, &mut orig_to_copy)?
                .expect("stream annotations are filtered before copying");
            copy_and_transform_appearance_streams(self.pdf, &copied, cm)?;
            let rect = transformed_annotation_rectangle(&copied, cm)?;
            copied.replace_key(b"/Rect", rect)?;
            replace_annotation_page(&copied, new_page)?;
            transformed.new_annotations.push(copied);
        }

        Ok(transformed)
    }

    /// Copy annotations from a different PDF, then apply the same per-place
    /// duplication and geometry transform as [`Self::transform_annotations`].
    ///
    /// `copy_foreign_object` owns the source-to-target graph copy and keeps
    /// source identity stable across the field-tree and annotation work in
    /// the same per-annotation transform loop.
    /// Source/destination `/DA` and `/Q` defaults are reconciled by pinning
    /// the source value onto a copied field that has no explicit value of
    /// its own, matching qpdf's `adjustInheritedFields`. This path also
    /// reconciles foreign field `/DA`, `/DR`, and destination `/AcroForm/DR`
    /// resource-name conflicts and privatizes copied appearance resources.
    #[allow(clippy::mutable_key_type)]
    pub(crate) fn transform_annotations_from<RS: Read + Seek>(
        &mut self,
        old_annots: ObjectHandle,
        cm: Matrix,
        source: &mut Pdf<RS>,
    ) -> Result<AnnotationTransformResult> {
        let mut source_helper = AcroFormDocumentHelper::new(source)?;
        self.transform_annotations_from_with_source_helper(old_annots, cm, &mut source_helper, None)
    }

    #[allow(clippy::mutable_key_type)]
    fn transform_annotations_from_with_source_helper<RS: Read + Seek>(
        &mut self,
        old_annots: ObjectHandle,
        cm: Matrix,
        source_helper: &mut AcroFormDocumentHelper<'_, RS>,
        new_page: Option<&ObjectHandle>,
    ) -> Result<AnnotationTransformResult> {
        let mut transformed = AnnotationTransformResult::default();
        let source_defaults = source_helper.canonical_acroform_defaults()?;
        old_annots.try_dereference()?;
        let Some(annotations) = old_annots.try_as_array()? else {
            return Ok(transformed);
        };
        // Snapshot only the annotation array handles. qpdf resolves the
        // field association and starts copying each annotation in one loop;
        // do not pre-survey all top fields in a separate pass.
        let annotations = annotations.to_vec();
        let target_defaults = self.canonical_acroform_defaults()?;
        let inherited_overrides = InheritedFieldOverrides {
            override_da: source_defaults.default_appearance != target_defaults.default_appearance,
            source_default_da: source_defaults.default_appearance,
            override_q: source_defaults.quadding != target_defaults.quadding,
            source_default_q: source_defaults.quadding,
        };
        // qpdf copies the source `/DR` unconditionally up front, before the
        // annotation loop, whenever the source is foreign
        // (`QPDFAcroFormDocumentHelper.cc:736-754`). Preserve that ordering:
        // `copyForeignObject` allocates destination identities in this phase,
        // and QDF exposes those identities through its
        // `%% Original object ID` comments. Only the *merge* into the
        // destination `/AcroForm`/`/DR` (`init_dr_map`,
        // `QPDFAcroFormDocumentHelper.cc:772-800`) is lazy, deferred until
        // the first field is actually copied, so an annotation-only
        // (no-field) transform never creates a destination `/AcroForm`.
        let copied_source_resources = source_defaults
            .resources
            .clone()
            .map(|resources| {
                let resources = ensure_foreign_indirect(source_helper.pdf, resources)?;
                self.pdf.copy_foreign_object(&resources)
            })
            .transpose()?;
        let mut foreign_resources = None;

        let mut orig_to_copy = HashMap::<ObjectHandleIdentity, ObjectHandle>::new();
        let mut copied_field_trees = HashSet::<ObjectHandleIdentity>::new();
        let mut added_new_fields = BTreeSet::new();
        for annotation in annotations {
            annotation.try_dereference()?;
            let source_annotation = annotation;
            if source_annotation.as_stream_dict().is_some() {
                source_annotation.warn_if_possible("ignoring annotation that's a stream")?;
                continue;
            }
            let source_top_field = source_helper
                .canonical_field_for_annotation(source_annotation.clone())?
                .map(|field| source_helper.canonical_top_level_field(field))
                .transpose()?;
            let source_annotation = ensure_foreign_indirect(source_helper.pdf, source_annotation)?;

            if let Some(source_top_field) = source_top_field {
                let source_top_field =
                    ensure_foreign_indirect(source_helper.pdf, source_top_field)?;
                let copied_source_top = self.pdf.copy_foreign_object(&source_top_field)?;
                if copied_field_trees.insert(copied_source_top.identity_key()) {
                    // qpdf's `maybe_copy_object(top_field)` allocates the
                    // mutable field clone before the first field walk lazily
                    // initializes the destination `/AcroForm` and `/DR`
                    // (`QPDFAcroFormDocumentHelper.cc:884,920`).
                    // Keep that allocation order visible to QDF's original
                    // object-ID comments.
                    let copied_top = self
                        .copy_transform_object(&copied_source_top, &mut orig_to_copy)?
                        .expect("copy_transform_object always returns a non-stream clone");
                    let copied_top = if let Some(foreign_resources) = foreign_resources.as_ref() {
                        self.copy_field_tree_with_copied_top(
                            &copied_source_top,
                            copied_top,
                            &mut orig_to_copy,
                            Some(&inherited_overrides),
                            Some(foreign_resources),
                        )? // cov:ignore: LLVM maps this multiline field-tree call to a defensive continuation edge
                    } else {
                        // qpdf copies the top field and its immediate /Kids before
                        // lazily creating the destination /AcroForm and /DR
                        // (`QPDFAcroFormDocumentHelper.cc:884,920`).
                        // Preparing resources before the tree walk would assign
                        // those identities before the first widget.
                        let (copied_top, resources) = self
                            .copy_field_tree_with_lazy_foreign_resources(
                                &copied_source_top,
                                copied_top,
                                &mut orig_to_copy,
                                Some(&inherited_overrides),
                                copied_source_resources.clone(),
                                source_defaults.need_appearances,
                            )?; // cov:ignore: LLVM maps this multiline field-tree call to a defensive continuation edge
                        foreign_resources = Some(resources);
                        copied_top
                    };
                    if let Some(copied_ref) = copied_top.object_ref() {
                        if added_new_fields.insert(copied_ref) {
                            transformed.new_fields.push(copied_top);
                        }
                        // cov:ignore-start: inner-if closing braces are llvm-cov region artifacts; insertion path is exercised above.
                    }
                }
                // cov:ignore-end
            }

            // qpdf copies the foreign annotation only after the field tree has
            // been copied (`QPDFAcroFormDocumentHelper.cc:955-963`). Keeping
            // this order is observable in QDF object numbering and also lets
            // the field/annotation identity map reuse the copied widget.
            let copied_source_annotation = self.pdf.copy_foreign_object(&source_annotation)?;
            let copied = self
                .copy_transform_object(&copied_source_annotation, &mut orig_to_copy)?
                .expect("stream annotations are filtered before copying");
            let appearance_renames = foreign_resources.as_ref().map(|plan| &plan.renames);
            copy_and_transform_appearance_streams_with_renames(
                self.pdf,
                &copied,
                cm,
                appearance_renames,
            )?; // cov:ignore: LLVM maps this multiline appearance-transform call to a defensive continuation edge
            let rect = transformed_annotation_rectangle(&copied, cm)?;
            copied.replace_key(b"/Rect", rect)?;
            replace_annotation_page(&copied, new_page)?;
            transformed.new_annotations.push(copied);
        }

        Ok(transformed)
    }

    /// Fix copied annotations after a page has been copied within this PDF.
    ///
    /// This is qpdf's same-document
    /// `QPDFAcroFormDocumentHelper::fixCopiedAnnotations` boundary
    /// (`include/qpdf/QPDFAcroFormDocumentHelper.hh:196-210`,
    /// `libqpdf/QPDFAcroFormDocumentHelper.cc:1017-1047`). It returns without
    /// mutation when the source `/Annots` value is not an array or is empty.
    /// Otherwise it transforms with the identity matrix, replaces the
    /// destination `/Annots`, then adds and renames the copied fields.
    ///
    /// Use [`Self::fix_copied_annotations_with_new_fields`] to collect newly
    /// added field identities.
    pub fn fix_copied_annotations(
        &mut self,
        to_page: ObjectHandle,
        from_page: ObjectHandle,
    ) -> Result<()> {
        self.fix_copied_annotations_with_options(to_page, from_page, &BTreeSet::new(), None)
    }

    /// Fix same-document copied annotations and insert newly added field
    /// identities into `new_fields`, matching qpdf's optional
    /// `std::set<QPDFObjGen>*` output parameter. Existing entries are kept.
    #[allow(clippy::mutable_key_type)]
    pub fn fix_copied_annotations_with_new_fields(
        &mut self,
        to_page: ObjectHandle,
        from_page: ObjectHandle,
        new_fields: &mut BTreeSet<ObjGen>,
    ) -> Result<()> {
        self.fix_copied_annotations_with_options(
            to_page,
            from_page,
            &BTreeSet::new(),
            Some(new_fields),
        )
    }

    /// Fix annotations copied from `source` after a foreign page has been
    /// inserted into this document.
    ///
    /// `source` supplies qpdf's `from_afdh` ownership context; the
    /// replacement and field-addition order matches
    /// [`Self::fix_copied_annotations`].
    pub fn fix_copied_annotations_from<RS: Read + Seek>(
        &mut self,
        to_page: ObjectHandle,
        from_page: ObjectHandle,
        source: &mut Pdf<RS>,
    ) -> Result<()> {
        self.fix_copied_annotations_from_with_options(
            to_page,
            from_page,
            source,
            &BTreeSet::new(),
            None,
        )
    }

    /// Foreign-source variant of
    /// [`Self::fix_copied_annotations_with_new_fields`]. Existing entries in
    /// `new_fields` are kept.
    #[allow(clippy::mutable_key_type)]
    pub fn fix_copied_annotations_from_with_new_fields<RS: Read + Seek>(
        &mut self,
        to_page: ObjectHandle,
        from_page: ObjectHandle,
        source: &mut Pdf<RS>,
        new_fields: &mut BTreeSet<ObjGen>,
    ) -> Result<()> {
        self.fix_copied_annotations_from_with_options(
            to_page,
            from_page,
            source,
            &BTreeSet::new(),
            Some(new_fields),
        )
    }

    /// Page-selection route that keeps qpdf's live primary field-name
    /// reservations while using the same copied-annotation implementation.
    #[allow(clippy::mutable_key_type)]
    pub(crate) fn fix_copied_annotations_with_reserved_names(
        &mut self,
        to_page: ObjectHandle,
        from_page: ObjectHandle,
        reserved_names: &BTreeSet<Vec<u8>>,
    ) -> Result<()> {
        self.fix_copied_annotations_with_options(to_page, from_page, reserved_names, None)
    }

    /// Foreign page-selection route with qpdf's live primary field-name
    /// reservations.
    #[allow(clippy::mutable_key_type)]
    pub(crate) fn fix_copied_annotations_from_with_reserved_names<RS: Read + Seek>(
        &mut self,
        to_page: ObjectHandle,
        from_page: ObjectHandle,
        source: &mut Pdf<RS>,
        reserved_names: &BTreeSet<Vec<u8>>,
    ) -> Result<()> {
        self.fix_copied_annotations_from_with_options(
            to_page,
            from_page,
            source,
            reserved_names,
            None,
        )
    }

    /// qpdf 12.4.3 `AcroForm::fixCopiedAnnotations` drops a non-array
    /// `/Annots` from the source page with a warning and an empty one
    /// silently (`libqpdf/QPDFAcroFormDocumentHelper.cc:1189-1201`).
    fn nonempty_copied_annotations(from_page: &ObjectHandle) -> Result<Option<ObjectHandle>> {
        let old_annots = from_page.try_get_key(b"/Annots")?;
        if old_annots.try_is_null()? {
            return Ok(None);
        }
        if !old_annots.try_is_array()? {
            from_page.warn_if_possible("removing non-array /Annots")?;
            from_page.remove_key(b"/Annots")?;
            return Ok(None);
        }
        if old_annots.try_get_array_n_items()? == 0 {
            from_page.remove_key(b"/Annots")?;
            return Ok(None);
        }
        Ok(Some(old_annots))
    }

    #[allow(clippy::mutable_key_type)]
    fn fix_copied_annotations_with_options(
        &mut self,
        to_page: ObjectHandle,
        from_page: ObjectHandle,
        reserved_names: &BTreeSet<Vec<u8>>,
        new_fields: Option<&mut BTreeSet<ObjGen>>,
    ) -> Result<()> {
        let Some(old_annots) = Self::nonempty_copied_annotations(&from_page)? else {
            return Ok(());
        };
        let transformed =
            self.transform_annotations_for_page(old_annots, Matrix::default(), Some(&to_page))?;
        self.finish_fix_copied_annotations(to_page, transformed, reserved_names, new_fields)
    }

    #[allow(clippy::mutable_key_type)]
    fn fix_copied_annotations_from_with_options<RS: Read + Seek>(
        &mut self,
        to_page: ObjectHandle,
        from_page: ObjectHandle,
        source: &mut Pdf<RS>,
        reserved_names: &BTreeSet<Vec<u8>>,
        new_fields: Option<&mut BTreeSet<ObjGen>>,
    ) -> Result<()> {
        let Some(old_annots) = Self::nonempty_copied_annotations(&from_page)? else {
            return Ok(());
        };
        let mut source_helper = AcroFormDocumentHelper::new(source)?;
        let transformed = self.transform_annotations_from_with_source_helper(
            old_annots,
            Matrix::default(),
            &mut source_helper,
            Some(&to_page),
        )?;
        self.finish_fix_copied_annotations(to_page, transformed, reserved_names, new_fields)
    }

    #[allow(clippy::mutable_key_type)]
    fn finish_fix_copied_annotations(
        &mut self,
        to_page: ObjectHandle,
        transformed: AnnotationTransformResult,
        reserved_names: &BTreeSet<Vec<u8>>,
        new_fields: Option<&mut BTreeSet<ObjGen>>,
    ) -> Result<()> {
        let AnnotationTransformResult {
            new_annotations,
            new_fields: copied_fields,
            ..
        } = transformed;
        to_page.replace_key(b"/Annots", ObjectHandle::array(new_annotations))?;
        self.add_and_rename_form_fields_with_reserved_names(copied_fields.clone(), reserved_names)?;
        if let Some(new_fields) = new_fields {
            for field in copied_fields {
                new_fields.insert(field.get_obj_gen());
            }
        }
        Ok(())
    }

    /// Copy `/Annots` for a foreign page with qpdf's page-selection field-tree
    /// analysis boundary.
    ///
    /// The page-selection caller uses this internal route while postponing
    /// orphan-widget analysis until the final output tree is complete.
    #[allow(clippy::mutable_key_type)]
    pub(crate) fn fix_copied_annotations_from_with_field_tree_only<RS: Read + Seek>(
        &mut self,
        to_page: ObjectHandle,
        from_page: ObjectHandle,
        source: &mut Pdf<RS>,
        reserved_names: &BTreeSet<Vec<u8>>,
    ) -> Result<()> {
        self.fix_copied_annotations_from_with_options(
            to_page,
            from_page,
            source,
            reserved_names,
            None,
        )
    }

    #[allow(clippy::mutable_key_type)]
    fn copy_transform_object(
        &mut self,
        source: &ObjectHandle,
        orig_to_copy: &mut HashMap<ObjectHandleIdentity, ObjectHandle>,
    ) -> Result<Option<ObjectHandle>> {
        source.try_dereference()?;
        let identity = source.identity_key();
        if let Some(copied) = orig_to_copy.get(&identity) {
            return Ok(Some(copied.clone()));
        }
        let copied = self
            .pdf
            .make_indirect_object_handle(source.shallow_copy()?)?;
        orig_to_copy.insert(identity, copied.clone());
        Ok(Some(copied))
    }

    #[allow(clippy::mutable_key_type)]
    fn canonical_top_level_field(&mut self, start: ObjectHandle) -> Result<ObjectHandle> {
        start.try_dereference()?;
        let mut current = start;
        let mut seen = HashSet::new();
        loop {
            if !seen.insert(current.identity_key()) {
                return Ok(current);
            }
            let parent = current.try_get_key(b"/Parent")?;
            if parent.try_is_null()? {
                return Ok(current);
            }
            parent.try_dereference()?;
            current = parent;
            // qpdf's `getKeyIfDict` checks only whether the receiver is null;
            // a non-dictionary parent is followed once, emits the normal
            // dictionary type warning from `getKey`, and is returned as the
            // top-level handle (`QPDFFormFieldObjectHelper.cc:36-47`).
            if !current.try_is_dictionary()? {
                let _ = current.try_get_key(b"/Parent")?;
                return Ok(current);
            }
        }
    }

    #[allow(clippy::mutable_key_type)]
    fn copy_field_tree(
        &mut self,
        top_field: &ObjectHandle,
        orig_to_copy: &mut HashMap<ObjectHandleIdentity, ObjectHandle>,
    ) -> Result<ObjectHandle> {
        self.copy_field_tree_with_overrides(top_field, orig_to_copy, None, None)
    }

    #[allow(clippy::mutable_key_type)]
    fn copy_field_tree_with_overrides(
        &mut self,
        top_field: &ObjectHandle,
        orig_to_copy: &mut HashMap<ObjectHandleIdentity, ObjectHandle>,
        inherited_overrides: Option<&InheritedFieldOverrides>,
        foreign_resources: Option<&ForeignResourcePlan>,
    ) -> Result<ObjectHandle> {
        let copied_top = self
            .copy_transform_object(top_field, orig_to_copy)?
            .ok_or_else(|| Error::Unsupported("AcroForm top-level field is a stream".into()))?;
        self.copy_field_tree_with_copied_top(
            top_field,
            copied_top,
            orig_to_copy,
            inherited_overrides,
            foreign_resources,
        )
    }

    #[allow(clippy::mutable_key_type)]
    fn copy_field_tree_with_copied_top(
        &mut self,
        top_field: &ObjectHandle,
        copied_top: ObjectHandle,
        orig_to_copy: &mut HashMap<ObjectHandleIdentity, ObjectHandle>,
        inherited_overrides: Option<&InheritedFieldOverrides>,
        foreign_resources: Option<&ForeignResourcePlan>,
    ) -> Result<ObjectHandle> {
        let mut queue = VecDeque::from([(top_field.clone(), copied_top.clone())]);
        let mut seen = HashSet::new();

        while let Some((source, copied)) = queue.pop_front() {
            self.copy_field_tree_node(
                (source, copied),
                orig_to_copy,
                &mut seen,
                &mut queue,
                inherited_overrides,
                foreign_resources,
            )?; // cov:ignore: LLVM attributes this multiline helper-call continuation to the defensive error edge
        }

        Ok(copied_top)
    }

    /// Copy the first foreign field tree with qpdf's lazy `/AcroForm`/`/DR`
    /// allocation boundary.
    #[allow(clippy::mutable_key_type)]
    fn copy_field_tree_with_lazy_foreign_resources(
        &mut self,
        top_field: &ObjectHandle,
        copied_top: ObjectHandle,
        orig_to_copy: &mut HashMap<ObjectHandleIdentity, ObjectHandle>,
        inherited_overrides: Option<&InheritedFieldOverrides>,
        source_resources: Option<ObjectHandle>,
        source_need_appearances: bool,
    ) -> Result<(ObjectHandle, ForeignResourcePlan)> {
        let mut queue = VecDeque::from([(top_field.clone(), copied_top.clone())]);
        let mut seen = HashSet::new();
        let (source, copied) = queue
            .pop_front()
            .expect("lazy foreign field tree starts with its top field");
        self.copy_field_tree_node(
            (source, copied),
            orig_to_copy,
            &mut seen,
            &mut queue,
            inherited_overrides,
            None,
        )?; // cov:ignore: LLVM attributes this multiline helper-call continuation to the defensive error edge

        let resources =
            self.prepare_foreign_resource_plan(source_resources, source_need_appearances)?;
        self.adjust_foreign_field_resources(&copied_top, &resources)?;
        while let Some((source, copied)) = queue.pop_front() {
            self.copy_field_tree_node(
                (source, copied),
                orig_to_copy,
                &mut seen,
                &mut queue,
                inherited_overrides,
                Some(&resources),
            )?; // cov:ignore: LLVM attributes this multiline helper-call continuation to the defensive error edge
        }

        Ok((copied_top, resources))
    }

    #[allow(clippy::mutable_key_type)]
    fn copy_field_tree_node(
        &mut self,
        node: (ObjectHandle, ObjectHandle),
        orig_to_copy: &mut HashMap<ObjectHandleIdentity, ObjectHandle>,
        seen: &mut HashSet<ObjectHandleIdentity>,
        queue: &mut VecDeque<(ObjectHandle, ObjectHandle)>,
        inherited_overrides: Option<&InheritedFieldOverrides>,
        foreign_resources: Option<&ForeignResourcePlan>,
    ) -> Result<()> {
        let (source, copied) = node;
        source.try_dereference()?;
        if !seen.insert(source.identity_key()) {
            return Ok(());
        }

        let parent = copied.try_get_key(b"/Parent")?;
        if !parent.try_is_null()? {
            parent.try_dereference()?;
            if let Some(parent_copy) = orig_to_copy.get(&parent.identity_key()) {
                copied.replace_key(b"/Parent", parent_copy.clone())?;
            } else {
                parent.warn_if_possible(
                    "while traversing an AcroForm field, found a parent that had not been seen",
                )?; // cov:ignore: warning continuation is an llvm-cov defensive error-edge artifact
            }
        }

        let kids_holder = copied.try_get_key(b"/Kids")?;
        kids_holder.try_dereference()?;
        // qpdf's `if (kids.isArray()) { ... }` (`QPDFAcroFormDocumentHelper.cc:900-909`)
        // is a plain conditional, not an early exit: a terminal field with
        // no `/Kids` still falls through to the unconditional
        // `adjustInheritedFields` call below (`:914-917`).
        if let Some(kids) = kids_holder.try_as_array()? {
            for (index, kid) in kids.into_iter().enumerate() {
                kid.try_dereference()?;
                let Some(copied_kid) = self.copy_transform_object(&kid, orig_to_copy)? else {
                    continue; // cov:ignore: defensive compatibility arm; stream copies now propagate qpdf's clone error
                };
                kids_holder.set_array_item(index, copied_kid.clone())?;
                queue.push_back((kid, copied_kid));
            }
        }
        if let Some(inherited_overrides) = inherited_overrides {
            self.adjust_inherited_field(&copied, inherited_overrides)?;
        }
        if let Some(foreign_resources) = foreign_resources {
            self.adjust_foreign_field_resources(&copied, foreign_resources)?;
        }
        Ok(())
    }

    #[allow(clippy::mutable_key_type)]
    fn adjust_foreign_field_resources(
        &mut self,
        field: &ObjectHandle,
        resources: &ForeignResourcePlan,
    ) -> Result<()> {
        if field.try_has_key(b"/DR")? {
            field.replace_key(b"/DR", resources.destination_resources.clone())?;
        }
        let default_appearance = field.try_get_key(b"/DA")?;
        default_appearance.try_dereference()?;
        let Some(default_appearance) = default_appearance.try_as_string()? else {
            return Ok(());
        };
        if resources.renames.is_empty() {
            return Ok(());
        }
        // qpdf's `adjustDefaultAppearances` decodes `/DA` via `getUTF8Value()`
        // before tokenizing it as content-stream syntax
        // (`QPDFAcroFormDocumentHelper.cc:596`), rather than tokenizing the
        // raw stored bytes; the filtered result is then written back as raw
        // bytes via `newString`, not re-encoded through `newUnicodeString`
        // (`:609`).
        let default_appearance = decode_field_name(&default_appearance).into_bytes();
        // qpdf creates a destination-owned temporary indirect stream before
        // parsing `/DA`, so parser warnings carry `object N G stream N G` and
        // the allocation is visible to later object numbering
        // (`QPDFAcroFormDocumentHelper.cc:590-609`).
        let default_appearance_stream = self
            .pdf
            .new_stream_with_data(Rc::new(default_appearance.clone()))?;
        let mut finder = ResourceFinder::default();
        if let Err(error) = default_appearance_stream.parse_as_contents(&mut finder) {
            // qpdf catches parse failures from the temporary /DA stream and
            // re-warns through the field (`QPDFAcroFormDocumentHelper.cc:597-603`)
            // instead of letting the scan error disappear at this boundary.
            let warning =
                format!("Unable to parse /DA: {error}; this form field may not update properly");
            field.warn_if_possible(&warning)?;
            return Ok(());
        }
        let rewritten = match filter_resource_names_from_stream(
            &default_appearance_stream,
            &resources.renames,
            finder.names_by_resource_type(),
        ) {
            Ok(rewritten) => rewritten,
            Err(error) => {
                let warning = format!(
                    "Unable to parse /DA: {error}; this form field may not update properly"
                );
                field.warn_if_possible(&warning)?;
                return Ok(());
            }
        };
        if rewritten != default_appearance {
            field.replace_key(b"/DA", ObjectHandle::string(rewritten))?;
        } // cov:ignore: LLVM maps this replacement-branch closing edge separately
        Ok(())
    }

    /// Pin foreign-copied inherited `/DA` and `/Q` values when the source and
    /// destination document defaults differ, matching qpdf's
    /// `adjustInheritedFields` (`QPDFAcroFormDocumentHelper.cc:442-484`).
    #[allow(clippy::mutable_key_type)]
    fn adjust_inherited_field(
        &mut self,
        field: &ObjectHandle,
        overrides: &InheritedFieldOverrides,
    ) -> Result<()> {
        if overrides.override_da && !self.field_has_explicit_value(field, b"/DA")? {
            let current = self.effective_field_appearance(field)?;
            if current != overrides.source_default_da {
                // cov:ignore-start: LLVM maps this multiline default-appearance replacement to a defensive continuation edge.
                field.replace_key(
                    b"/DA",
                    ObjectHandle::string(crate::pdf_string::new_unicode_string(
                        &overrides.source_default_da,
                    )),
                )?;
                // cov:ignore-end
            } // cov:ignore: default-appearance branch join is an llvm-cov region artifact
        } // cov:ignore: default-appearance branch join is an llvm-cov region artifact
        if overrides.override_q && !self.field_has_explicit_value(field, b"/Q")? {
            let current = self.effective_field_quadding(field)?;
            if current != overrides.source_default_q {
                field.replace_key(b"/Q", ObjectHandle::integer(overrides.source_default_q))?;
            } // cov:ignore: quadding branch join is an llvm-cov region artifact
        } // cov:ignore: quadding branch join is an llvm-cov region artifact
        Ok(())
    }

    #[allow(clippy::mutable_key_type)]
    fn field_has_explicit_value(&mut self, start: &ObjectHandle, key: &[u8]) -> Result<bool> {
        start.try_dereference()?;
        let mut current = start.clone();
        let mut seen = HashSet::new();
        loop {
            if !seen.insert(current.identity_key()) {
                return Ok(false);
            }
            if current.try_has_key(key)? {
                return Ok(true);
            }
            let parent = current.try_get_key(b"/Parent")?;
            if parent.try_is_null()? || !parent.try_is_dictionary()? {
                return Ok(false);
            }
            parent.try_dereference()?;
            current = parent;
        }
    }

    #[allow(clippy::mutable_key_type)]
    fn effective_field_appearance(&mut self, start: &ObjectHandle) -> Result<Vec<u8>> {
        start.try_dereference()?;
        let mut current = start.clone();
        let mut seen = HashSet::new();
        loop {
            if !seen.insert(current.identity_key()) {
                break;
            }
            let appearance = current.try_get_key(b"/DA")?;
            appearance.try_dereference()?;
            if let Some(value) = appearance.try_as_string()? {
                return Ok(decode_field_name(&value).into_bytes());
            }
            if !appearance.try_is_null()? {
                break;
            }
            let parent = current.try_get_key(b"/Parent")?;
            if parent.try_is_null()? || !parent.try_is_dictionary()? {
                break;
            }
            parent.try_dereference()?;
            current = parent;
        }
        Ok(self.canonical_acroform_defaults()?.default_appearance)
    }

    #[allow(clippy::mutable_key_type)]
    fn effective_field_quadding(&mut self, start: &ObjectHandle) -> Result<i64> {
        start.try_dereference()?;
        let mut current = start.clone();
        let mut seen = HashSet::new();
        loop {
            if !seen.insert(current.identity_key()) {
                break;
            }
            let quadding = current.try_get_key(b"/Q")?;
            if let Some(value) = quadding.try_as_integer()? {
                return Ok(value);
            }
            if !quadding.try_is_null()? {
                break;
            }
            let parent = current.try_get_key(b"/Parent")?;
            if parent.try_is_null()? || !parent.try_is_dictionary()? {
                break;
            }
            parent.try_dereference()?;
            current = parent;
        }
        Ok(self.canonical_acroform_defaults()?.quadding)
    }

    /// Append copied fields while reserving primary names that qpdf keeps in
    /// its live collision index during `--pages` selection.
    #[allow(clippy::mutable_key_type)]
    pub(crate) fn add_and_rename_form_fields_with_reserved_names(
        &mut self,
        fields: Vec<ObjectHandle>,
        reserved_names: &BTreeSet<Vec<u8>>,
    ) -> Result<()> {
        self.analyze()?;
        if fields.is_empty() {
            return Ok(());
        }
        let mut existing_names: BTreeSet<String> = {
            let cache = self.cache.borrow();
            cache
                .as_ref()
                .expect("analyze always installs an AcroForm cache")
                .name_to_fields
                .keys()
                .cloned()
                .collect()
        };
        existing_names.extend(reserved_names.iter().map(|name| decode_field_name(name)));
        let mut renames = BTreeMap::<String, Vec<u8>>::new();
        let mut seen = HashSet::new();
        let mut queue: VecDeque<ObjectHandle> = fields.iter().cloned().collect();

        while let Some(field) = queue.pop_front() {
            field.try_dereference()?;
            if !seen.insert(field.identity_key()) {
                continue;
            }

            let kids = field.try_get_key(b"/Kids")?;
            kids.try_dereference()?;
            if let Some(kids) = kids.try_as_array()? {
                queue.extend(kids);
            }

            if !field.try_has_key(b"/T")? {
                continue;
            }
            let old_name = self.canonical_fully_qualified_name(field.clone())?;
            let append = if let Some(append) = renames.get(&old_name) {
                append.clone()
            } else {
                let mut append = Vec::new();
                let mut candidate = old_name.clone();
                let mut suffix = 0_u32;
                while existing_names.contains(&candidate) {
                    suffix = suffix.checked_add(1).ok_or_else(|| {
                        // cov:ignore-start: exhausting the u32 suffix space requires over four billion colliding fields
                        Error::Unsupported("field name suffix space exhausted".into())
                        // cov:ignore-end
                    })?; // cov:ignore: exhausting the u32 suffix space is infeasible for a PDF fixture
                    append = format!("+{suffix}").into_bytes();
                    candidate = old_name.clone();
                    candidate.push_str(std::str::from_utf8(&append).unwrap_or_default());
                }
                renames.insert(old_name.clone(), append.clone());
                append
            };

            if !append.is_empty() {
                let current_name = field.try_get_key(b"/T")?;
                // qpdf appends to the *decoded* name (`getUTF8Value() + append`,
                // `QPDFAcroFormDocumentHelper.cc:99-103`), not the raw stored
                // bytes -- a `/T` stored as UTF-16BE or PDFDocEncoded would
                // otherwise have the ASCII suffix appended mid-codepoint.
                current_name.try_dereference()?;
                let raw = current_name.try_as_string()?.unwrap_or_default();
                let mut partial = decode_field_name(&raw).into_bytes();
                partial.extend_from_slice(&append);
                // cov:ignore-start: LLVM maps this multiline mutation to a defensive continuation edge.
                field.replace_key(
                    b"/T",
                    ObjectHandle::string(crate::pdf_string::new_unicode_string(&partial)),
                )?;
                // cov:ignore-end
            }
        }

        let acroform = self.canonical_get_or_create_acroform()?;
        let fields_array = acroform.try_get_key(b"/Fields")?;
        let fields_array = if fields_array.try_is_array()? {
            fields_array
        } else {
            let replacement = ObjectHandle::array(Vec::new());
            acroform.replace_key(b"/Fields", replacement.clone())?;
            replacement
        };
        for field in &fields {
            fields_array.append_array_item(field.clone())?;
        }
        for field in fields {
            self.update_cached_field(field, None)?;
        }
        Ok(())
    }

    /// Append copied top-level fields and rename conflicting qualified names.
    ///
    /// This is qpdf's public `addAndRenameFormFields` API
    /// (`libqpdf/QPDFAcroFormDocumentHelper.cc:62-110`). The reserved-name
    /// variant remains an internal page-selection route because qpdf's live
    /// primary-name reservation is owned by `QPDFJob::handlePageSpecs`, not by
    /// this public helper boundary.
    #[allow(clippy::mutable_key_type)]
    pub fn add_and_rename_form_fields(&mut self, fields: Vec<ObjectHandle>) -> Result<()> {
        self.add_and_rename_form_fields_with_reserved_names(fields, &BTreeSet::new())
    }

    /// Add one form field without renaming it, matching qpdf's public
    /// `QPDFAcroFormDocumentHelper::addFormField`
    /// (`include/qpdf/QPDFAcroFormDocumentHelper.hh:88-93`,
    /// `libqpdf/QPDFAcroFormDocumentHelper.cc:49-59`). Same-name fields are
    /// retained as distinct entries, as in qpdf.
    pub fn add_form_field(&mut self, field: ObjectHandle) -> Result<()> {
        self.add_form_fields(vec![field])
    }

    /// Append copied top-level fields without renaming them, mirroring qpdf's
    /// `addFormField` (`QPDFAcroFormDocumentHelper.cc:49-59`). The
    /// `flattenRotation` caller has already removed the original field tree,
    /// so qpdf deliberately uses this no-rename route rather than
    /// `addAndRenameFormFields`.
    #[allow(clippy::mutable_key_type)]
    pub(crate) fn add_form_fields(&mut self, fields: Vec<ObjectHandle>) -> Result<()> {
        if fields.is_empty() {
            return Ok(());
        }

        let acroform = self.canonical_get_or_create_acroform()?;
        let fields_array = acroform.try_get_key(b"/Fields")?;
        let fields_array = if fields_array.try_is_array()? {
            fields_array
        } else {
            let replacement = ObjectHandle::array(Vec::new());
            acroform.replace_key(b"/Fields", replacement.clone())?;
            replacement
        };
        for field in &fields {
            fields_array.append_array_item(field.clone())?;
        }
        for field in fields {
            self.update_cached_field(field, None)?;
        }
        Ok(())
    }

    fn update_cached_field(
        &mut self,
        field: ObjectHandle,
        parent: Option<ObjectHandle>,
    ) -> Result<()> {
        let Some(mut cache) = self.cache.borrow_mut().take() else {
            return Ok(());
        };
        let result = self.traverse_field_handles(field, parent.as_ref(), 0, &mut cache);
        *self.cache.borrow_mut() = Some(cache);
        result.map(|_| ())
    }

    pub(crate) fn canonical_get_or_create_acroform(&mut self) -> Result<ObjectHandle> {
        // qpdf's getOrCreateAcroForm starts from QPDF::getRoot and mutates
        // that live handle (`QPDFAcroFormDocumentHelper.cc:37-46`). A direct
        // trailer /Root therefore remains direct; only the newly created
        // AcroForm gets an indirect identity when needed.
        let root = self.pdf.root_handle()?;
        let acroform = root.try_get_key(b"/AcroForm")?;
        if acroform.try_is_dictionary()? {
            return Ok(acroform);
        }

        let created = self
            .pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(vec![(
                b"/Fields".to_vec(),
                ObjectHandle::array(Vec::new()),
            )]))?;
        root.replace_key(b"/AcroForm", created.clone())?;
        Ok(created)
    }

    fn prepare_foreign_resource_plan(
        &mut self,
        source_resources: Option<ObjectHandle>,
        source_need_appearances: bool,
    ) -> Result<ForeignResourcePlan> {
        let destination_resources = self.canonical_get_or_create_acroform_resources()?;
        let mut conflicts = ResourceConflicts::new();
        destination_resources.make_resources_indirect(self.pdf)?;
        // A missing source `/DR` mirrors qpdf's null `from_dr`
        // (`QPDFAcroFormDocumentHelper.cc:735`): the destination `/DR`
        // still gets created/promoted above, but there is nothing to merge.
        if let Some(source_resources) = source_resources {
            source_resources.make_resources_indirect(self.pdf)?;
            destination_resources
                .merge_resources_with_conflicts(&source_resources, Some(&mut conflicts))?;
        }
        if source_need_appearances {
            self.set_need_appearances(true)?;
        }
        Ok(ForeignResourcePlan {
            destination_resources,
            renames: resource_renames_from_conflicts(&conflicts),
        })
    }

    #[allow(clippy::mutable_key_type)]
    fn canonical_get_or_create_acroform_resources(&mut self) -> Result<ObjectHandle> {
        let acroform = self.canonical_get_or_create_acroform()?;
        let resources = acroform.try_get_key(b"/DR")?;
        if resources.try_is_dictionary()? {
            if resources.object_ref().is_some() {
                return Ok(resources);
            }
            let indirect = self
                .pdf
                .make_indirect_object_handle(resources.shallow_copy()?)?;
            acroform.replace_key(b"/DR", indirect.clone())?;
            return Ok(indirect);
        }

        let created = self
            .pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(Vec::new()))?;
        acroform.replace_key(b"/DR", created.clone())?;
        Ok(created)
    }

    fn canonical_acroform_defaults(&mut self) -> Result<AcroFormDefaults> {
        let Some(acroform) = self.canonical_acroform()? else {
            return Ok(AcroFormDefaults::default());
        };
        let appearance = acroform.try_get_key(b"/DA")?;
        appearance.try_dereference()?;
        let quadding = acroform.try_get_key(b"/Q")?;
        let resources = acroform.try_get_key(b"/DR")?;
        let need_appearances = acroform.try_get_key(b"/NeedAppearances")?;
        need_appearances.try_dereference()?;
        Ok(AcroFormDefaults {
            default_appearance: appearance
                .try_as_string()?
                .map(|value| decode_field_name(&value).into_bytes())
                .unwrap_or_default(),
            quadding: quadding.try_as_integer()?.unwrap_or(0),
            resources: resources.try_is_dictionary()?.then_some(resources),
            need_appearances: need_appearances.as_boolean() == Some(true),
        })
    }

    fn canonical_fully_qualified_name(&mut self, start: ObjectHandle) -> Result<String> {
        Ok(crate::form_field_object_helper::form_node_fully_qualified_name(start)?.0)
    }

    /// Return the live field handle for a widget annotation, mirroring
    /// `QPDFAcroFormDocumentHelper::getFieldForAnnotation`
    /// (`libqpdf/QPDFAcroFormDocumentHelper.cc:218-232`).
    fn canonical_field_for_annotation(
        &mut self,
        annotation: ObjectHandle,
    ) -> Result<Option<ObjectHandle>> {
        annotation.try_dereference()?;
        if !annotation.try_is_dictionary_of_type_with_subtype(b"", b"Widget")? {
            return Ok(None);
        }
        self.analyze()?;
        let cache = self.cache.borrow();
        let cache = cache
            .as_ref()
            .expect("analyze always installs an AcroForm cache");
        if !is_indirect_handle(&annotation) {
            // qpdf's annotation_to_field map uses the shared
            // QPDFObjGen(0, 0) key for every direct orphan Widget. A later
            // direct Widget therefore resolves to the first orphan field.
            // A raw indirect Widget is not a direct object, so it must not
            // fall into this bucket -- it keeps its cached association.
            return Ok(cache.direct_orphan_field.clone());
        }
        Ok(cache
            .annotation_to_field
            .get(&annotation.identity_key())
            .cloned())
    }

    /// Return whether a copied annotation set contains a Widget that the
    /// incremental field-tree update did not register.
    ///
    /// qpdf's `copyAnnotations` calls `addAndRenameFormFields` before it
    /// appends the copied annotations (`QPDFPageObjectHelper.cc:992-1039`,
    /// `QPDFPageObjectHelper::copyAnnotations`, not
    /// `QPDFAcroFormDocumentHelper.cc`).
    /// That call updates the warm association cache for every Widget reachable
    /// through a newly added field's `/Kids` tree. A Widget without such a
    /// field remains visible only to qpdf's full page orphan scan, so the
    /// caller must invalidate the shared cache in that case. Non-Widget
    /// annotations cannot affect the field association cache.
    pub(crate) fn copied_annotations_require_cache_invalidation(
        &mut self,
        annotations: &[ObjectHandle],
    ) -> Result<bool> {
        for annotation in annotations {
            annotation.try_dereference()?;
            if annotation.try_is_dictionary_of_type_with_subtype(b"", b"Widget")?
                && self
                    .canonical_field_for_annotation(annotation.clone())?
                    .is_none()
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn canonical_acroform(&mut self) -> Result<Option<ObjectHandle>> {
        // `root_handle` accepts a direct trailer /Root the same way qpdf's
        // `getRoot` does; a missing/dangling/non-dictionary root degrades to
        // "no AcroForm" here exactly as the pre-existing `root_ref()`-based
        // checks did.
        let Ok(root) = self.pdf.root_handle() else {
            return Ok(None);
        };
        let acroform = root.try_get_key(b"/AcroForm")?;
        Ok(acroform.try_is_dictionary()?.then_some(acroform))
    }

    /// qpdf 12.4.4 `AcroForm::traverseField`
    /// (`libqpdf/QPDFAcroFormDocumentHelper.cc:380-507`). Returns whether the
    /// object may stay in the field tree; a kid for which this is false joins
    /// the bad fields, which later traversals skip.
    fn traverse_field_handles(
        &mut self,
        field: ObjectHandle,
        parent: Option<&ObjectHandle>,
        depth: usize,
        cache: &mut AcroFormCache,
    ) -> Result<bool> {
        if depth > FORM_NODE_MAX_DEPTH {
            // Arbitrarily cut off recursion at a fixed depth to avoid
            // specially crafted files that could cause stack overflow.
            return Ok(false);
        }

        field.try_dereference()?;
        let Some(object_gen) = field
            .qpdf_obj_gen()
            .filter(|object_gen| object_gen.is_indirect())
        else {
            field.warn_if_possible(
                "encountered a direct object as a field or annotation while traversing /AcroForm; ignoring field or annotation",
            )?; // cov:ignore: warning continuation is an llvm-cov defensive error-edge artifact
            return Ok(false);
        };
        if parent.is_some_and(|parent| parent.is_same_object_as(&field)) {
            field.warn_if_possible("loop detected while traversing /AcroForm")?;
            return Ok(false);
        }
        if !field.try_is_dictionary()? {
            field.warn_if_possible(
                "encountered a non-dictionary as a field or annotation while traversing /AcroForm; ignoring field or annotation",
            )?; // cov:ignore: warning continuation is an llvm-cov defensive error-edge artifact
            return Ok(false);
        }
        if cache.unnamed_fields.contains(&object_gen) {
            cache.bad_fields.insert(object_gen);
        }
        let identity = field.identity_key();
        if cache.field_handles.contains_key(&identity)
            || cache.field_to_name.contains_key(&identity)
            || cache.annotation_to_field.contains_key(&identity)
            || cache.bad_fields.contains(&object_gen)
        {
            field.warn_if_possible("loop detected while traversing /AcroForm")?;
            return Ok(false);
        }

        // FormNode::field and FormNode::widget
        // (`libqpdf/qpdf/AcroForm.hh:674-698`).
        let kids = field.try_get_key(b"/Kids")?;
        kids.try_dereference()?;
        let kids = kids.try_as_array()?;
        let partial = field.try_get_key(b"/T")?;
        partial.try_dereference()?;
        let has_partial_name = partial.try_is_string()?;
        // FormNode::FT inherits /FT (`libqpdf/qpdf/AcroForm.hh:478-481`).
        let has_field_type = FormFieldObjectHelper::from_object_handle(field.clone(), self.pdf)
            .get_field_type()?
            .is_some();
        let is_field = has_partial_name || kids.is_some() || has_field_type;
        let is_annotation = kids.is_none()
            && (field.try_has_key(b"/Subtype")?
                || field.try_has_key(b"/Rect")?
                || field.try_has_key(b"/AP")?);

        if !is_field && !is_annotation {
            field.warn_if_possible(
                "encountered an object that is neither field nor annotation while traversing /AcroForm",
            )?;
            return Ok(false);
        }

        if is_annotation {
            let owning_field = if is_field {
                field.clone()
            } else {
                // qpdf records an annotation in /Fields that is not a field
                // under its empty parent handle.
                parent.cloned().unwrap_or_else(ObjectHandle::null)
            };
            record_association(cache, field.clone(), owning_field);
        }

        if !is_field {
            return Ok(true);
        }

        if depth == 0 && field.try_has_key(b"/Parent")? {
            // A field in /Fields is a root field and has no parent, but a
            // file may also list a kid in /Fields; leave the /Parent of such
            // a kid alone, since its name depends on it.
            if !parent_lists_field(&field)? {
                field.warn_if_possible(
                    "encountered a top-level field with an invalid /Parent entry while traversing /AcroForm; removing /Parent",
                )?;
                field.remove_key(b"/Parent")?;
            }
        }

        if let Some(parent) = parent.filter(|_| depth != 0) {
            let current_parent = field.try_get_key(b"/Parent")?;
            if !current_parent.is_same_object_as(parent) {
                if parent_lists_field(&field)? {
                    field.warn_if_possible(
                        "while traversing /AcroForm found field with two parents",
                    )?;
                    return Ok(true);
                }
                let parent_kids = parent_kids(&field)?;
                if parent_kids.iter().any(|kid| kid.is_same_object_as(parent)) {
                    field.warn_if_possible("loop detected while traversing /AcroForm")?;
                    return Ok(false);
                }
                field.warn_if_possible(
                    "encountered invalid /Parent entry while traversing /AcroForm; correcting",
                )?;
                field.replace_key(b"/Parent", parent.clone())?;
            }
        }

        if has_partial_name {
            let (name, truncated) =
                crate::form_field_object_helper::form_node_fully_qualified_name(field.clone())?;
            if truncated {
                field.warn_if_possible(&format!(
                    "fully qualified name of form field is longer than {FORM_NODE_MAX_NAME_LENGTH} bytes; using a truncated name"
                ))?;
            }
            record_field_name(cache, field.clone(), name);
        } else if !is_annotation {
            cache.unnamed_fields.insert(object_gen);
        }

        for kid in kids.unwrap_or_default() {
            let kid_object_gen = qpdf_obj_gen_for_removal(&kid);
            if cache.bad_fields.contains(&kid_object_gen) {
                continue;
            }
            // qpdf bounds this recursion at FORM_NODE_MAX_DEPTH levels, but a
            // debug build's frames can still exhaust a small (Windows, 1 MiB)
            // stack before that, so grow the stack here as the other deep
            // walks do. Output is unaffected.
            let traversed = stacker::maybe_grow(
                TRAVERSE_FIELD_STACK_RED_ZONE,
                TRAVERSE_FIELD_STACK_GROWTH_SIZE,
                || self.traverse_field_handles(kid, Some(&field), depth + 1, cache),
            );
            if !traversed? {
                cache.bad_fields.insert(kid_object_gen);
            }
        }
        Ok(true)
    }

    /// Return whether the catalog visibly contains an `/AcroForm` entry.
    ///
    /// This mirrors `QPDFAcroFormDocumentHelper::hasAcroForm`
    /// (`libqpdf/QPDFAcroFormDocumentHelper.cc:32-36`): the entry need not
    /// resolve to a dictionary, but a missing, direct-null, or dangling-null
    /// value is treated as absent.
    ///
    /// # Errors
    ///
    /// A missing `/Root` is treated as an absent AcroForm, as in the
    /// helper's existing rootless no-op path. A malformed (non-dictionary)
    /// catalog, or any other error while reading the catalog handle, is
    /// propagated.
    pub fn has_acro_form(&mut self) -> Result<bool> {
        // qpdf's hasAcroForm calls getRoot().hasKey directly
        // (`QPDFAcroFormDocumentHelper.cc:32-36`), so a direct Catalog is a
        // valid receiver just like an indirect one. Only a genuinely absent
        // `/Root` keeps this helper's established no-op contract; a
        // malformed catalog or a resolution failure while reaching it must
        // still propagate, matching this method's pre-existing behavior.
        if self.pdf.trailer_key_handle(b"Root").is_null() {
            return Ok(false);
        }
        let root = self.pdf.root_handle()?;
        root.try_has_key(b"/AcroForm")
    }

    /// Return the field's inherited `/V` value.
    ///
    /// # Errors
    ///
    /// - [`Error::Unsupported`] when a field-tree node is not a dictionary, or
    ///   when the field-tree depth limit is exceeded.
    /// - Any error from canonical ObjectHandle resolution.
    pub fn field_value(&mut self, field_ref: ObjectRef) -> Result<Option<ObjectHandle>> {
        FormFieldObjectHelper::new(field_ref, self.pdf).field_value()
    }

    /// Return qpdf's `/AcroForm /NeedAppearances` value.
    ///
    /// Missing, malformed, or non-boolean values read as `false`, matching
    /// `QPDFAcroFormDocumentHelper::getNeedAppearances`
    /// (`libqpdf/QPDFAcroFormDocumentHelper.cc:365-374`).
    ///
    /// # Errors
    ///
    /// Propagates errors while resolving the catalog and AcroForm handles.
    pub fn get_need_appearances(&mut self) -> Result<bool> {
        let Some(acroform) = self.canonical_acroform()? else {
            return Ok(false);
        };
        let value = acroform.try_get_key(b"/NeedAppearances")?;
        value.try_dereference()?;
        Ok(value.as_boolean() == Some(true))
    }

    /// Set or remove `/AcroForm /NeedAppearances`.
    ///
    /// `true` replaces the entry with a direct boolean. `false` removes the
    /// entry unconditionally. A missing or non-dictionary `/AcroForm` emits
    /// qpdf's warning from the Catalog and returns without mutation, matching
    /// `setNeedAppearances` (`libqpdf/QPDFAcroFormDocumentHelper.cc:376-391`).
    ///
    /// # Errors
    ///
    /// Propagates errors while resolving `/AcroForm`, reporting the Catalog
    /// warning, or mutating a live handle. If the Catalog cannot be resolved,
    /// this retains the existing no-document no-op behavior.
    pub fn set_need_appearances(&mut self, value: bool) -> Result<()> {
        let Ok(catalog) = self.pdf.root_handle() else {
            return Ok(());
        };
        let acroform = catalog.try_get_key(b"/AcroForm")?;
        if !acroform.try_is_dictionary()? {
            catalog.warn_if_possible(
                "ignoring call to QPDFAcroFormDocumentHelper::setNeedAppearances on a file that lacks an /AcroForm dictionary",
            )?;
            return Ok(());
        }
        if value {
            acroform.replace_key(b"/NeedAppearances", ObjectHandle::boolean(true))?;
            Ok(())
        } else {
            acroform.remove_key(b"/NeedAppearances")?;
            Ok(())
        }
    }

    /// Generate appearances when `/NeedAppearances` is true, then remove the
    /// marker.
    ///
    /// Raw page handles and Widget annotations are visited in qpdf's document
    /// order. Each Widget is resolved through the cached AcroForm
    /// annotation-to-field map;
    /// text and choice fields use the canonical appearance renderer, while
    /// checkbox and radio fields reset their value through the form-field
    /// helper so their `/AS` state agrees with `/V`. Other button fields are
    /// intentionally left untouched, matching qpdf's
    /// `generateAppearancesIfNeeded` (`libqpdf/QPDFAcroFormDocumentHelper.cc:393-417`).
    ///
    /// # Errors
    ///
    /// Propagates errors while resolving the page tree, widget associations,
    /// fields, or generated appearance streams.
    pub fn generate_appearances_if_needed(&mut self) -> Result<()> {
        if !self.get_need_appearances()? {
            return Ok(());
        }

        let page_handles = crate::PageDocumentHelper::new(self.pdf).get_all_pages()?;
        for page_handle in page_handles {
            let widgets = self.get_widget_annotations_for_page(page_handle)?;
            for widget in widgets {
                let Some(field) = self.canonical_field_for_annotation(widget.clone())? else {
                    continue;
                };
                let mut form_field = FormFieldObjectHelper::from_object_handle(field, self.pdf);
                if form_field.get_field_type()?.as_deref() == Some(b"/Btn") {
                    if form_field.is_checkbox()? || form_field.is_radio_button()? {
                        let value = form_field.field_value()?.unwrap_or_else(ObjectHandle::null);
                        form_field.set_value_with_options(value, false)?;
                    } // cov:ignore: llvm-cov maps this covered branch closing brace to a zero-count structural region
                } else {
                    form_field.generate_appearance_for_handle(widget)?;
                }
            }
        }

        self.set_need_appearances(false)
    }

    /// Set the field's direct `/V` value.
    ///
    /// This updates the field dictionary itself. It does not synthesize widget
    /// appearance streams.
    ///
    /// # Errors
    ///
    /// - [`Error::Unsupported`] when `field_ref` does not resolve to a
    ///   dictionary.
    /// - Any error from canonical ObjectHandle resolution.
    pub fn set_field_value(&mut self, field_ref: ObjectRef, value: ObjectHandle) -> Result<()> {
        FormFieldObjectHelper::new(field_ref, self.pdf).set_field_attribute(b"V", value)
    }

    /// Set `/AcroForm/DA`, creating `/AcroForm` if needed.
    ///
    /// # Errors
    ///
    /// - [`Error::System`] when the document has no valid `/Root` Catalog.
    /// - [`Error::Unsupported`] when `/AcroForm` does not resolve to a
    ///   dictionary, or when the object-number space is exhausted while
    ///   creating `/AcroForm`.
    /// - Any error from canonical ObjectHandle resolution.
    pub fn set_default_appearance(&mut self, appearance: Vec<u8>) -> Result<()> {
        let acroform_ref = self.ensure_acroform_ref()?;
        let acroform = self.resolve_dict(acroform_ref, "AcroForm")?;
        acroform.replace_key(b"/DA", ObjectHandle::string(appearance))?;
        Ok(())
    }

    fn acroform_ref(&mut self) -> Result<Option<ObjectRef>> {
        let catalog = self.pdf.root_handle()?;
        let acroform = catalog.try_get_key(b"/AcroForm")?;
        Ok(acroform.object_ref())
    }

    fn acroform_dict(&mut self) -> Result<Option<ObjectHandle>> {
        // Keep the helper's established rootless no-op behavior while using
        // the canonical direct-or-indirect root gate for valid Catalogs.
        // Only a genuinely absent `/Root` is a no-op; a malformed catalog or
        // a resolution failure while reaching it must still propagate, as
        // `resolve_dict` did before this method accepted a direct root.
        if self.pdf.trailer_key_handle(b"Root").is_null() {
            return Ok(None);
        }
        let catalog = self.pdf.root_handle()?;
        let acroform = catalog.try_get_key(b"/AcroForm")?;
        Ok(acroform.try_is_dictionary()?.then_some(acroform))
    }

    pub(crate) fn ensure_acroform_ref(&mut self) -> Result<ObjectRef> {
        if let Some(existing_ref) = self.acroform_ref()? {
            return Ok(existing_ref);
        }

        // Keep the Catalog as a live handle: qpdf's getOrCreateAcroForm
        // mutates the result of getRoot() and does not require an ObjectRef
        // for a direct trailer Catalog (`QPDFAcroFormDocumentHelper.cc:37-46`).
        let catalog = self.pdf.root_handle()?;
        let existing = catalog.try_get_key(b"/AcroForm")?;
        let acroform = if existing.try_is_dictionary()? {
            existing.shallow_copy()?
        } else {
            ObjectHandle::dictionary(vec![(b"/Fields".to_vec(), ObjectHandle::array(Vec::new()))])
        };
        let new_acroform = self.pdf.make_indirect_object_handle(acroform)?;
        let new_ref = new_acroform
            .object_ref()
            .expect("make_indirect_object_handle returns an indirect handle");
        catalog.replace_key(b"/AcroForm", new_acroform)?;
        self.invalidate_cache();
        Ok(new_ref)
    }

    fn resolve_dict(&mut self, object_ref: ObjectRef, label: &str) -> Result<ObjectHandle> {
        let handle = self.pdf.get_object_handle(object_ref);
        handle.try_dereference()?;
        if handle.try_is_dictionary()? {
            Ok(handle)
        } else {
            Err(Error::Unsupported(format!(
                "{label} object {object_ref} is not a dictionary"
            )))
        }
    }

    fn resolve_field_dict(&mut self, field_ref: ObjectRef) -> Result<ObjectHandle> {
        self.resolve_dict(field_ref, "field")
    }

    fn walk_field_tree(
        &mut self,
        field_ref: ObjectRef,
        seen: &mut BTreeSet<ObjectRef>,
        out: &mut Vec<ObjectRef>,
    ) -> Result<()> {
        self.walk_field_tree_rec(field_ref, seen, out, 0)
    }

    fn walk_field_tree_rec(
        &mut self,
        field_ref: ObjectRef,
        seen: &mut BTreeSet<ObjectRef>,
        out: &mut Vec<ObjectRef>,
        depth: usize,
    ) -> Result<()> {
        if depth > DEFAULT_MAX_ACROFORM_DEPTH {
            return Err(Error::Unsupported(format!(
                "AcroForm field tree depth exceeds maximum of {DEFAULT_MAX_ACROFORM_DEPTH}"
            )));
        }
        if !seen.insert(field_ref) {
            return Ok(());
        }
        out.push(field_ref);

        let field = self.resolve_field_dict(field_ref)?;
        let Some(kids) = resolve_array_value(field.try_get_key(b"/Kids")?)? else {
            return Ok(());
        };
        for kid in kids {
            if let Some(kid_ref) = kid.object_ref() {
                self.walk_field_tree_rec(kid_ref, seen, out, depth + 1)?;
            }
        }
        Ok(())
    }

    fn walk_field_info_tree(
        &mut self,
        field_ref: ObjectRef,
        inherited: FieldInheritance,
        seen: &mut BTreeSet<ObjectRef>,
        out: &mut Vec<AcroFormFieldInfo>,
        depth: usize,
    ) -> Result<()> {
        if depth > DEFAULT_MAX_ACROFORM_DEPTH {
            return Err(Error::Unsupported(format!(
                "AcroForm field tree depth exceeds maximum of {DEFAULT_MAX_ACROFORM_DEPTH}"
            )));
        }
        if !seen.insert(field_ref) {
            return Ok(());
        }

        let field = self.resolve_field_dict(field_ref)?;
        if is_pure_widget_annotation(&field)? {
            return Ok(());
        }
        let current = inherited.apply(&field)?;
        let partial_name = deref_leaf_handle(field.try_get_key(b"/T")?)?
            .as_ref()
            .and_then(ObjectHandle::peek_as_string)
            .map(|name| name.to_vec());

        out.push(AcroFormFieldInfo {
            object_ref: field_ref,
            partial_name,
            full_name: current.full_name.clone(),
            field_type: current.field_type.clone(),
            value: current.value.clone(),
            default_value: current.default_value.clone(),
            field_flags: current.field_flags,
            default_appearance: current.default_appearance.clone(),
            quadding: current.quadding,
            max_len: current.max_len,
        });

        let Some(kids) = resolve_array_value(field.try_get_key(b"/Kids")?)? else {
            return Ok(());
        };
        for kid in kids {
            if let Some(kid_ref) = kid.object_ref() {
                self.walk_field_info_tree(kid_ref, current.clone(), seen, out, depth + 1)?;
            }
        }
        Ok(())
    }
}

impl FieldInheritance {
    fn apply(&self, field: &ObjectHandle) -> Result<Self> {
        let partial_name = deref_leaf_handle(field.try_get_key(b"/T")?)?
            .as_ref()
            .and_then(ObjectHandle::peek_as_string)
            .map(|name| decode_field_name(&name));
        let full_name = match (self.full_name.is_empty(), partial_name.as_deref()) {
            (_, None) => self.full_name.clone(),
            (true, Some(name)) => name.to_string(),
            (false, Some(name)) => format!("{}.{}", self.full_name, name),
        };

        Ok(Self {
            full_name,
            field_type: inherited_name(field, b"/FT")?.or_else(|| self.field_type.clone()),
            value: inherited_object(field, b"/V")?.or_else(|| self.value.clone()),
            default_value: inherited_object(field, b"/DV")?.or_else(|| self.default_value.clone()),
            field_flags: inherited_integer(field, b"/Ff")?.or(self.field_flags),
            default_appearance: inherited_object(field, b"/DA")?
                .or_else(|| self.default_appearance.clone()),
            quadding: inherited_integer(field, b"/Q")?.or(self.quadding),
            max_len: inherited_integer(field, b"/MaxLen")?.or(self.max_len),
        })
    }
}

impl<R: Read + Seek> Pdf<R> {
    /// Return a high-level AcroForm helper for this document.
    pub fn acroform(&mut self) -> Result<AcroFormDocumentHelper<'_, R>> {
        AcroFormDocumentHelper::new(self)
    }
}

fn copy_and_transform_appearance_streams<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    annotation: &ObjectHandle,
    cm: Matrix,
) -> Result<()> {
    copy_and_transform_appearance_streams_with_renames(pdf, annotation, cm, None)
}

/// Copy and transform annotation appearance streams, then apply qpdf's
/// appearance-resource privatization for a foreign AcroForm merge.
///
/// The resource-replacer implementation is called through the canonical
/// `ObjectHandle` path after all appearance streams for one annotation have
/// been copied. qpdf first collects every copied stream and then adjusts their
/// matrices/resources (`QPDFAcroFormDocumentHelper.cc:967-1010`), so this
/// two-phase shape also preserves its allocation order.
fn copy_and_transform_appearance_streams_with_renames<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    annotation: &ObjectHandle,
    cm: Matrix,
    renames: Option<&ResourceRenames>,
) -> Result<()> {
    let appearance = annotation.try_get_key(b"/AP")?;
    appearance.try_dereference()?;
    if !appearance.try_is_dictionary()? {
        return Ok(());
    }

    let mut copied_streams = Vec::new();
    for key in appearance.try_get_keys()? {
        let entry = appearance.try_get_key(&key)?;
        entry.try_dereference()?;
        if entry.as_stream_dict().is_some() {
            let copied = entry.copy_stream()?;
            appearance.replace_key(&key, copied.clone())?;
            copied_streams.push(copied);
            continue;
        }
        if !entry.try_is_dictionary()? {
            continue;
        }
        for state in entry.try_get_keys()? {
            let stream = entry.try_get_key(&state)?;
            stream.try_dereference()?;
            if stream.as_stream_dict().is_some() {
                let copied = stream.copy_stream()?;
                entry.replace_key(&state, copied.clone())?;
                copied_streams.push(copied);
            }
        }
    }
    for copied in copied_streams {
        transform_appearance_stream_matrix(&copied, cm)?;
        adjust_copied_appearance_resources(pdf, &copied, renames)?;
    }
    Ok(())
}

fn adjust_copied_appearance_resources<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    copied: &ObjectHandle,
    renames: Option<&ResourceRenames>,
) -> Result<()> {
    let Some(renames) = renames.filter(|renames| !renames.is_empty()) else {
        return Ok(());
    };
    let mut dr_map = DrMap::new();
    for (category, category_renames) in renames {
        for (old_name, new_name) in category_renames {
            dr_map.insert_rename(category, old_name.clone(), new_name.clone());
        }
    }
    crate::overlay_appearance_stream::adjust_appearance_stream_handle(pdf, copied, &dr_map)
}

fn transform_appearance_stream_matrix(stream: &ObjectHandle, cm: Matrix) -> Result<()> {
    let Some(dictionary) = stream.as_stream_dict() else {
        return Ok(());
    };
    let matrix = dictionary.try_get_key(b"/Matrix")?;
    matrix.try_dereference()?;
    let had_matrix = matrix.try_is_array()?;
    let mut transformed = if had_matrix {
        matrix_from_handle(&matrix)?.unwrap_or_default()
    } else {
        Matrix::default()
    };
    transformed.concat(cm);
    if had_matrix || transformed != Matrix::default() {
        // cov:ignore-start: LLVM maps this multiline replacement to a defensive continuation edge.
        dictionary.replace_key(
            b"/Matrix",
            ObjectHandle::array(
                transformed
                    .get_as_matrix()
                    .into_iter()
                    .map(ObjectHandle::real)
                    .collect(),
            ),
        )?;
        // cov:ignore-end
    }
    Ok(())
}

fn matrix_from_handle(handle: &ObjectHandle) -> Result<Option<Matrix>> {
    // qpdf's getArrayAsMatrix resolves both the array receiver and each
    // numeric child (`QPDFObjectHandle.cc:839-853`). The caller has already
    // established that `/Matrix` is an array, but its six number handles may
    // still be indirect.
    let Some(items) = handle.try_as_array()? else {
        return Ok(None);
    };
    if items.len() != 6 {
        return Ok(None);
    }
    let mut numbers = [0.0; 6];
    for (index, item) in items.iter().enumerate() {
        let Some(value) = item.try_get_value_as_number()? else {
            return Ok(None);
        };
        numbers[index] = value;
    }
    Ok(Some(Matrix::from(numbers)))
}

#[cfg(test)]
mod appearance_matrix_accessor_tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn pdf_with_indirect_matrix_components() -> Pdf<Cursor<Vec<u8>>> {
        let objects: [&[u8]; 7] = [
            b"1 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> /Matrix [2 0 R 3 0 R 4 0 R 5 0 R 6 0 R 7 0 R] >>\nendobj\n",
            b"2 0 obj\n2\nendobj\n",
            b"3 0 obj\n0.5\nendobj\n",
            b"4 0 obj\n0\nendobj\n",
            b"5 0 obj\n3\nendobj\n",
            b"6 0 obj\n10\nendobj\n",
            b"7 0 obj\n11\nendobj\n",
        ];
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::with_capacity(objects.len());
        for object in objects {
            offsets.push(bytes.len());
            bytes.extend_from_slice(object);
        }
        let xref_offset = bytes.len();
        writeln!(&mut bytes, "xref\n0 {}", objects.len() + 1).unwrap();
        bytes.extend_from_slice(b"0000000000 65535 f \n");
        for offset in offsets {
            writeln!(&mut bytes, "{offset:010} 00000 n ").unwrap();
        }
        writeln!(
            &mut bytes,
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF",
            objects.len() + 1
        )
        .unwrap();
        Pdf::open_mem_owned(bytes).expect("open PDF with indirect matrix components")
    }

    #[test]
    fn matrix_from_handle_resolves_indirect_numeric_components_like_qpdf() {
        let mut pdf = pdf_with_indirect_matrix_components();
        let matrix = pdf
            .root_handle()
            .expect("catalog")
            .try_get_key(b"/Matrix")
            .expect("matrix handle");
        assert!(!matrix.as_array().expect("direct matrix array")[0].is_resolved());

        assert_eq!(
            matrix_from_handle(&matrix).expect("resolve matrix components"),
            Some(Matrix::from([2.0, 0.5, 0.0, 3.0, 10.0, 11.0]))
        );
    }

    #[test]
    fn matrix_from_handle_keeps_default_for_invalid_shapes_like_qpdf() {
        assert_eq!(
            matrix_from_handle(&ObjectHandle::integer(42)).expect("non-array matrix"),
            None
        );
        assert_eq!(
            matrix_from_handle(&ObjectHandle::array(vec![ObjectHandle::integer(1)]))
                .expect("short matrix"),
            None
        );
        assert_eq!(
            matrix_from_handle(&ObjectHandle::array(vec![
                ObjectHandle::integer(1),
                ObjectHandle::integer(0),
                ObjectHandle::integer(0),
                ObjectHandle::integer(1),
                ObjectHandle::integer(0),
                ObjectHandle::name(b"not-a-number".to_vec()),
            ]))
            .expect("nonnumeric matrix component"),
            None
        );
    }
}

fn ensure_foreign_indirect<R: Read + Seek>(
    source: &mut Pdf<R>,
    handle: ObjectHandle,
) -> Result<ObjectHandle> {
    if handle.object_ref().is_some() {
        return Ok(handle);
    }
    source.make_indirect_object_handle(handle)
}

/// Resolve one level of indirection for a metadata leaf handle. A resolved
/// null (freed/unknown ref) is treated as absent to match qpdf's inherited
/// value lookup. Direct values pass through unchanged.
fn deref_leaf_handle(value: ObjectHandle) -> Result<Option<ObjectHandle>> {
    value.try_dereference()?;
    Ok((!value.try_is_null()?).then_some(value))
}

fn inherited_object(field: &ObjectHandle, key: &[u8]) -> Result<Option<ObjectHandle>> {
    deref_leaf_handle(field.try_get_key(key)?)
}

fn inherited_name(field: &ObjectHandle, key: &[u8]) -> Result<Option<Vec<u8>>> {
    match inherited_object(field, key)? {
        Some(value) => Ok(value.try_as_name()?),
        None => Ok(None),
    }
}

fn inherited_integer(field: &ObjectHandle, key: &[u8]) -> Result<Option<i64>> {
    match inherited_object(field, key)? {
        Some(value) => Ok(value.try_as_integer()?),
        None => Ok(None),
    }
}

/// Point a copied annotation's `/P` at the page it was copied to, when it
/// has one (`libqpdf/QPDFAcroFormDocumentHelper.cc:1166-1168`).
fn replace_annotation_page(
    annotation: &ObjectHandle,
    new_page: Option<&ObjectHandle>,
) -> Result<()> {
    if let Some(new_page) = new_page {
        if annotation.try_has_key(b"/P")? {
            annotation.replace_key(b"/P", new_page.clone())?;
        }
    }
    Ok(())
}

fn transformed_annotation_rectangle(annotation: &ObjectHandle, cm: Matrix) -> Result<ObjectHandle> {
    let rect = annotation.try_get_key(b"/Rect")?;
    let rectangle = match rect.try_as_array()? {
        Some(items) if items.len() == 4 => {
            let mut numbers = [0.0; 4];
            let mut valid = true;
            for (index, item) in items.iter().enumerate() {
                item.try_dereference()?;
                if let Some(number) = item
                    .try_as_integer()?
                    .map(|value| value as f64)
                    .or_else(|| item.as_real())
                {
                    numbers[index] = number;
                } else {
                    valid = false;
                    break;
                }
            }
            if valid {
                Rectangle::new(
                    numbers[0].min(numbers[2]),
                    numbers[1].min(numbers[3]),
                    numbers[0].max(numbers[2]),
                    numbers[1].max(numbers[3]),
                )
            } else {
                Rectangle::default()
            }
        }
        _ => Rectangle::default(),
    };
    let transformed = cm.transform_rectangle(rectangle);
    Ok(ObjectHandle::array(
        [
            transformed.llx,
            transformed.lly,
            transformed.urx,
            transformed.ury,
        ]
        .into_iter()
        .map(ObjectHandle::real)
        .collect(),
    ))
}

fn is_pure_widget_annotation(field: &ObjectHandle) -> Result<bool> {
    let is_widget = field
        .try_get_key(b"/Subtype")?
        .try_as_name()?
        .is_some_and(|name| name == b"Widget");
    let mut has_field_entries = false;
    for key in [
        b"/T".as_slice(),
        b"/FT".as_slice(),
        b"/Kids".as_slice(),
        b"/V".as_slice(),
        b"/DV".as_slice(),
        b"/Ff".as_slice(),
        b"/TU".as_slice(),
        b"/TM".as_slice(),
        b"/DA".as_slice(),
        b"/Q".as_slice(),
        b"/MaxLen".as_slice(),
    ] {
        if field.try_has_key(key)? {
            has_field_entries = true;
            break;
        }
    }

    Ok(is_widget && !has_field_entries)
}

fn decode_field_name(name: &[u8]) -> String {
    // qpdf's getUTF8Value path delegates to pdf_doc_to_utf8, which replaces
    // undefined PDFDocEncoding bytes with U+FFFD
    // (QPDF_String.cc:162-172; QUtil.cc:1772-1788). The JSON decoder
    // intentionally returns None for such bytes, so it is not the right
    // fallback for field names.
    String::from_utf8_lossy(&utf8_value(name)).into_owned()
}

impl<'a, R: Read + Seek> AcroFormDocumentHelper<'a, R> {
    pub(crate) fn top_level_field_handles(&mut self) -> Result<Vec<ObjectHandle>> {
        let Some(acroform) = self.acroform_dict()? else {
            return Ok(Vec::new());
        };
        resolve_array_value(acroform.try_get_key(b"/Fields")?)
            .map(|fields| fields.unwrap_or_default())
    }

    pub(crate) fn top_level_fields(&mut self) -> Result<Vec<ObjectRef>> {
        Ok(self
            .top_level_field_handles()?
            .into_iter()
            .filter_map(|item| item.object_ref())
            .collect())
    }

    /// Whether the document has an `/AcroForm` dictionary whose `/Fields`
    /// resolves to an array, of any length including empty. This is qpdf's
    /// exact gate for rebuilding `/Fields` after page selection
    /// (`QPDFJob.cc:2609-2610`, `this_afdh->hasAcroForm() &&
    /// fields.isArray()`) — distinct from [`Self::top_level_fields`], which
    /// collapses "no `/AcroForm`", "`/Fields` absent", and "`/Fields` is a
    /// non-empty array" into the same empty `Vec` and cannot signal whether
    /// the rebuild gate should fire at all.
    pub(crate) fn has_fields_array(&mut self) -> Result<bool> {
        let Some(acroform) = self.acroform_dict()? else {
            return Ok(false);
        };
        Ok(resolve_array_value(acroform.try_get_key(b"/Fields")?)?.is_some())
    }
}

fn resolve_array_value(value: ObjectHandle) -> Result<Option<Vec<ObjectHandle>>> {
    // One hop only, like qpdf: `QPDFObjectHandle::isArray` resolves a single
    // indirect reference (`libqpdf/QPDFObjectHandle.cc` `dereference()`), so a
    // doubled-indirect carrier (`/Fields 20 0 R → 21 0 R → [..]`) is *not*
    // followed to its terminal. Live qpdf 11.9.0 agrees, warning
    // "/Fields key of /AcroForm dictionary is not an array; ignoring".
    value.try_as_array()
}

fn resource_renames_from_conflicts(conflicts: &ResourceConflicts) -> ResourceRenames {
    conflicts
        .iter()
        .map(|(category, category_conflicts)| {
            (
                without_pdf_name_slash(category),
                category_conflicts
                    .iter()
                    .map(|(old_name, new_name)| {
                        (
                            without_pdf_name_slash(old_name),
                            without_pdf_name_slash(new_name),
                        )
                    })
                    .collect(),
            )
        })
        .collect()
}

fn without_pdf_name_slash(value: &[u8]) -> Vec<u8> {
    value.strip_prefix(b"/").unwrap_or(value).to_vec()
}

#[cfg(test)]
#[allow(clippy::mutable_key_type)]
mod final_handle_tests {
    use super::{AcroFormDocumentHelper, ForeignResourcePlan, InheritedFieldOverrides};
    use crate::object_handle::ObjectValue;
    use crate::pipeline::{Pipeline, PipelineError, PipelineResult};
    use crate::{FormFieldObjectHelper, Logger, ObjectHandle, ObjectRef, Pdf};
    use std::collections::{BTreeSet, HashMap};
    use std::io::Cursor;
    use std::sync::{Arc, Mutex};

    struct FailingWarningSink;

    impl Pipeline for FailingWarningSink {
        // cov:ignore-start: mandatory test-sink metadata has no behavioral role
        fn identifier(&self) -> &str {
            "acroform test warning sink"
        }
        // cov:ignore-end

        fn write(&mut self, _data: &[u8]) -> PipelineResult<()> {
            Err(PipelineError::runtime("acroform warning sink failed"))
        }

        // cov:ignore-start: the failure sink never reaches finish after write fails
        fn finish(&mut self) -> PipelineResult<()> {
            Ok(())
        }
        // cov:ignore-end
    }

    struct RecordingWarningSink(Arc<Mutex<Vec<u8>>>);

    impl Pipeline for RecordingWarningSink {
        // cov:ignore-start: mandatory test-sink metadata has no behavioral role
        fn identifier(&self) -> &str {
            "acroform recording warning sink"
        }
        // cov:ignore-end

        fn write(&mut self, data: &[u8]) -> PipelineResult<()> {
            self.0
                .lock()
                .expect("acroform warning trace lock")
                .extend_from_slice(data);
            Ok(())
        }

        // cov:ignore-start: finish has no behavior beyond the Pipeline contract
        fn finish(&mut self) -> PipelineResult<()> {
            Ok(())
        }
        // cov:ignore-end
    }

    fn fixture(name: &str) -> Pdf<Cursor<Vec<u8>>> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/compat")
            .join(name);
        Pdf::open(Cursor::new(std::fs::read(path).expect("fixture exists"))).expect("fixture opens")
    }

    #[test]
    fn add_and_rename_form_fields_analyzes_even_when_the_field_list_is_empty() {
        let mut pdf = Pdf::empty().expect("empty PDF");
        let mut helper = AcroFormDocumentHelper::new(&mut pdf).expect("analyze empty form");
        helper.invalidate_cache();
        assert!(helper.cache.borrow().is_none());

        helper
            .add_and_rename_form_fields(Vec::new())
            .expect("empty addAndRenameFormFields still analyzes");

        assert!(helper.cache.borrow().is_some());
    }

    fn indirect_default_appearance_pdf() -> Pdf<Cursor<Vec<u8>>> {
        use std::io::Write;
        let objects: [&[u8]; 3] = [
            b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm << /DA 3 0 R /Fields [] >> >>\nendobj\n",
            b"2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n",
            b"3 0 obj\n(/Helv 11 Tf)\nendobj\n",
        ];
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::with_capacity(objects.len());
        for object in objects {
            offsets.push(bytes.len());
            bytes.extend_from_slice(object);
        }
        let xref_offset = bytes.len();
        writeln!(&mut bytes, "xref\n0 {}", objects.len() + 1).unwrap();
        bytes.extend_from_slice(b"0000000000 65535 f \n");
        for offset in offsets {
            writeln!(&mut bytes, "{offset:010} 00000 n ").unwrap();
        }
        writeln!(
            &mut bytes,
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF",
            objects.len() + 1
        )
        .unwrap();
        Pdf::open_mem_owned(bytes).expect("open PDF with indirect /DA string")
    }

    /// A raw indirect Widget is not a direct object. qpdf tests directness
    /// with `QPDFObjGen::isIndirect` (object number only), so such a Widget
    /// must keep its own cached association rather than falling into the
    /// shared `QPDFObjGen(0, 0)` direct-orphan bucket that
    /// `ObjectHandle::object_ref() == None` would route it to.
    #[test]
    fn raw_generation_widget_keeps_its_own_field_association() {
        let mut pdf = Pdf::empty().expect("empty PDF should open");
        let raw_widget = pdf.get_object_handle_by_raw_identity(11, 65_535);
        raw_widget.set_resolved(ObjectValue::Dictionary(
            [
                (b"/FT".to_vec(), ObjectHandle::name(b"Tx".to_vec())),
                (b"/T".to_vec(), ObjectHandle::string(b"raw".to_vec())),
                (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
                (
                    b"/Rect".to_vec(),
                    ObjectHandle::array(vec![
                        ObjectHandle::integer(0),
                        ObjectHandle::integer(0),
                        ObjectHandle::integer(10),
                        ObjectHandle::integer(10),
                    ]),
                ),
            ]
            .into_iter()
            .collect(),
        ));

        let catalog = pdf.root_handle().expect("empty PDF has a catalog");
        let acroform = pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(vec![(
                b"/Fields".to_vec(),
                ObjectHandle::array(vec![raw_widget.clone()]),
            )]))
            .expect("AcroForm allocation");
        catalog
            .replace_key(b"/AcroForm", acroform)
            .expect("install AcroForm");

        let mut helper =
            AcroFormDocumentHelper::new_for_field_tree(&mut pdf).expect("field-tree helper");
        let field = helper
            .get_field_for_annotation_handle(raw_widget.clone())
            .expect("association lookup");

        assert_eq!(
            field.qpdf_obj_gen(),
            raw_widget.qpdf_obj_gen(),
            "the raw Widget must resolve to its own merged field, not the direct-orphan bucket"
        );
        drop(helper);
    }

    #[test]
    fn get_form_fields_for_page_keeps_raw_top_level_fields_once_in_widget_order() {
        let mut pdf = Pdf::empty().expect("empty PDF should open");
        let catalog = pdf.root_handle().expect("empty PDF has a catalog");
        let pages = catalog
            .try_get_key(b"/Pages")
            .expect("empty PDF page-tree root");
        let raw_page = pdf.get_object_handle_by_raw_identity(17, 65_535);
        let field_a = pdf.get_object_handle_by_raw_identity(21, 65_535);
        let widget_a = pdf.get_object_handle_by_raw_identity(22, 65_535);
        let field_b = pdf.get_object_handle_by_raw_identity(23, 65_535);
        let widget_b = pdf.get_object_handle_by_raw_identity(24, 65_535);

        widget_a.set_resolved(ObjectValue::Dictionary(
            [
                (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
                (b"/Parent".to_vec(), field_a.clone()),
                (b"/P".to_vec(), raw_page.clone()),
            ]
            .into_iter()
            .collect(),
        ));
        widget_b.set_resolved(ObjectValue::Dictionary(
            [
                (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
                (b"/Parent".to_vec(), field_b.clone()),
                (b"/P".to_vec(), raw_page.clone()),
            ]
            .into_iter()
            .collect(),
        ));
        field_a.set_resolved(ObjectValue::Dictionary(
            [
                (b"/FT".to_vec(), ObjectHandle::name(b"Tx".to_vec())),
                (b"/T".to_vec(), ObjectHandle::string(b"field-a".to_vec())),
                (
                    b"/Kids".to_vec(),
                    ObjectHandle::array(vec![widget_a.clone()]),
                ),
            ]
            .into_iter()
            .collect(),
        ));
        field_b.set_resolved(ObjectValue::Dictionary(
            [
                (b"/FT".to_vec(), ObjectHandle::name(b"Tx".to_vec())),
                (b"/T".to_vec(), ObjectHandle::string(b"field-b".to_vec())),
                (
                    b"/Kids".to_vec(),
                    ObjectHandle::array(vec![widget_b.clone()]),
                ),
            ]
            .into_iter()
            .collect(),
        ));
        raw_page.set_resolved(ObjectValue::Dictionary(
            [
                (b"/Type".to_vec(), ObjectHandle::name(b"Page".to_vec())),
                (b"/Parent".to_vec(), pages.clone()),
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
                    ObjectHandle::array(vec![widget_b.clone(), widget_a.clone(), widget_a.clone()]),
                ),
            ]
            .into_iter()
            .collect(),
        ));
        pages
            .replace_key(b"/Kids", ObjectHandle::array(vec![raw_page.clone()]))
            .expect("install raw-generation page");
        pages
            .replace_key(b"/Count", ObjectHandle::integer(1))
            .expect("set page count");
        catalog
            .replace_key(
                b"/AcroForm",
                ObjectHandle::dictionary(vec![(
                    b"/Fields".to_vec(),
                    ObjectHandle::array(vec![field_a.clone(), field_b.clone()]),
                )]),
            )
            .expect("install AcroForm");

        let mut helper = AcroFormDocumentHelper::new(&mut pdf).expect("AcroForm helper");
        let fields = helper
            .get_form_fields_for_page(raw_page)
            .expect("page field lookup accepts raw identity");

        assert_eq!(
            fields
                .iter()
                .map(ObjectHandle::get_obj_gen)
                .collect::<Vec<_>>(),
            vec![
                crate::ObjGen::new(23, 65_535),
                crate::ObjGen::new(21, 65_535),
            ],
            "top-level fields follow first Widget order and deduplicate by raw ObjGen"
        );
    }

    #[test]
    fn generate_appearances_accepts_a_raw_generation_page() {
        let mut pdf = Pdf::empty().expect("empty PDF should open");
        let catalog = pdf.root_handle().expect("empty PDF has a catalog");
        let pages = catalog
            .try_get_key(b"/Pages")
            .expect("catalog page-tree root");
        let raw_page = pdf.get_object_handle_by_raw_identity(5, 65_535);
        let raw_widget = pdf.get_object_handle_by_raw_identity(6, 65_535);

        raw_widget.set_resolved(ObjectValue::Dictionary(
            [
                (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
                (b"/FT".to_vec(), ObjectHandle::name(b"Tx".to_vec())),
                (b"/T".to_vec(), ObjectHandle::string(b"raw-page".to_vec())),
                (b"/V".to_vec(), ObjectHandle::string(b"value".to_vec())),
                (
                    b"/Rect".to_vec(),
                    ObjectHandle::array(vec![
                        ObjectHandle::integer(0),
                        ObjectHandle::integer(0),
                        ObjectHandle::integer(100),
                        ObjectHandle::integer(20),
                    ]),
                ),
            ]
            .into_iter()
            .collect(),
        ));
        raw_page.set_resolved(ObjectValue::Dictionary(
            [
                (b"/Type".to_vec(), ObjectHandle::name(b"Page".to_vec())),
                (b"/Parent".to_vec(), pages.clone()),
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
                    ObjectHandle::array(vec![raw_widget.clone()]),
                ),
            ]
            .into_iter()
            .collect(),
        ));
        pages
            .replace_key(b"/Kids", ObjectHandle::array(vec![raw_page.clone()]))
            .expect("install raw-generation page");
        pages
            .replace_key(b"/Count", ObjectHandle::integer(1))
            .expect("set page count");
        raw_widget
            .replace_key(b"/P", raw_page)
            .expect("associate Widget with raw-generation page");

        let acroform = ObjectHandle::dictionary(vec![
            (
                b"/Fields".to_vec(),
                ObjectHandle::array(vec![raw_widget.clone()]),
            ),
            (b"/NeedAppearances".to_vec(), ObjectHandle::boolean(true)),
            (
                b"/DA".to_vec(),
                ObjectHandle::string(b"/Helv 12 Tf 0 g".to_vec()),
            ),
        ]);
        catalog
            .replace_key(b"/AcroForm", acroform.clone())
            .expect("install AcroForm");

        let mut helper = AcroFormDocumentHelper::new(&mut pdf).expect("AcroForm helper");
        helper
            .generate_appearances_if_needed()
            .expect("raw page should not require ObjectRef projection");
        drop(helper);

        assert!(raw_widget.try_has_key(b"/AP").expect("read appearance"));
        assert!(
            !acroform
                .try_has_key(b"/NeedAppearances")
                .expect("read appearance marker"),
            "successful generation clears /NeedAppearances"
        );
    }

    #[test]
    fn field_tree_cache_keeps_a_raw_generation_field_indirect() {
        let mut pdf = Pdf::empty().expect("empty PDF should open");
        let raw_field = pdf.get_object_handle_by_raw_identity(11, 65_535);
        raw_field.set_resolved(ObjectValue::Dictionary(
            [
                (b"/FT".to_vec(), ObjectHandle::name(b"Tx".to_vec())),
                (b"/T".to_vec(), ObjectHandle::string(b"raw".to_vec())),
                (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
                (
                    b"/Rect".to_vec(),
                    ObjectHandle::array(vec![
                        ObjectHandle::integer(0),
                        ObjectHandle::integer(0),
                        ObjectHandle::integer(10),
                        ObjectHandle::integer(10),
                    ]),
                ),
            ]
            .into_iter()
            .collect(),
        ));

        let catalog = pdf.root_handle().expect("empty PDF has a catalog");
        let acroform = pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(vec![(
                b"/Fields".to_vec(),
                ObjectHandle::array(vec![raw_field.clone()]),
            )]))
            .expect("AcroForm allocation");
        catalog
            .replace_key(b"/AcroForm", acroform)
            .expect("install AcroForm");

        let mut helper =
            AcroFormDocumentHelper::new_for_field_tree(&mut pdf).expect("field-tree helper");
        let fields = helper
            .get_form_fields()
            .expect("raw field should survive analysis");

        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].qpdf_obj_gen(), raw_field.qpdf_obj_gen());
        assert_eq!(fields[0].object_ref(), None);
        drop(helper);
        assert!(pdf.repair_diagnostics().entries().is_empty());
    }

    fn raw_field_has_parent(pdf: &mut Pdf<std::io::Cursor<Vec<u8>>>) -> bool {
        pdf.get_object_handle_by_raw_identity(11, 65_535)
            .try_has_key(b"/Parent")
            .expect("field dictionary")
    }

    #[test]
    fn field_tree_ends_a_reciprocal_direct_parent_cycle() {
        let mut pdf = Pdf::empty().expect("empty PDF should open");
        let raw_field = pdf.get_object_handle_by_raw_identity(11, 65_535);
        let direct_a =
            ObjectHandle::dictionary(vec![(b"/T".to_vec(), ObjectHandle::string(b"a".to_vec()))]);
        let direct_b =
            ObjectHandle::dictionary(vec![(b"/T".to_vec(), ObjectHandle::string(b"b".to_vec()))]);
        direct_a
            .replace_key(b"/Parent", direct_b.clone())
            .expect("direct parent link");
        direct_b
            .replace_key(b"/Parent", direct_a.clone())
            .expect("reciprocal direct parent link");
        raw_field.set_resolved(ObjectValue::Dictionary(
            [
                (b"/FT".to_vec(), ObjectHandle::name(b"Tx".to_vec())),
                (b"/T".to_vec(), ObjectHandle::string(b"child".to_vec())),
                (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
                (
                    b"/Rect".to_vec(),
                    ObjectHandle::array(vec![
                        ObjectHandle::integer(0),
                        ObjectHandle::integer(0),
                        ObjectHandle::integer(10),
                        ObjectHandle::integer(10),
                    ]),
                ),
                (b"/Parent".to_vec(), direct_a.clone()),
            ]
            .into_iter()
            .collect(),
        ));

        let catalog = pdf.root_handle().expect("empty PDF has a catalog");
        let acroform = pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(vec![(
                b"/Fields".to_vec(),
                ObjectHandle::array(vec![raw_field]),
            )]))
            .expect("AcroForm allocation");
        catalog
            .replace_key(b"/AcroForm", acroform)
            .expect("install AcroForm");

        // The depth limit ends a name walk through the direct cycle.
        let name = FormFieldObjectHelper::from_object_handle(direct_a, &mut pdf)
            .get_fully_qualified_name()
            .expect("the depth limit ends a direct cycle");
        assert_eq!(name.split('.').count(), 101);
        assert!(name.starts_with("a.b.") && name.ends_with(".b.a"));

        // The top-level field's /Parent does not list it, so the traversal
        // removes it.
        AcroFormDocumentHelper::new_for_field_tree(&mut pdf)
            .expect("a direct parent cycle is not an error");
        assert!(!raw_field_has_parent(&mut pdf));
        assert!(pdf.get_warnings().entries().iter().any(|warning| warning
            .get_message_detail()
            .ends_with(b"invalid /Parent entry while traversing /AcroForm; removing /Parent")));

        let mut indirect_pdf = Pdf::empty().expect("empty PDF should open");
        let indirect_cycle = indirect_pdf.get_object_handle_by_raw_identity(12, 0);
        indirect_cycle.set_resolved(ObjectValue::Dictionary(
            [
                (b"/FT".to_vec(), ObjectHandle::name(b"Tx".to_vec())),
                (b"/T".to_vec(), ObjectHandle::string(b"indirect".to_vec())),
                (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
                (
                    b"/Rect".to_vec(),
                    ObjectHandle::array(vec![
                        ObjectHandle::integer(0),
                        ObjectHandle::integer(0),
                        ObjectHandle::integer(10),
                        ObjectHandle::integer(10),
                    ]),
                ),
            ]
            .into_iter()
            .collect(),
        ));
        indirect_cycle
            .replace_key(b"/Parent", indirect_cycle.clone())
            .expect("indirect parent cycle link");
        let indirect_catalog = indirect_pdf.root_handle().expect("empty PDF has a catalog");
        let indirect_acroform = indirect_pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(vec![(
                b"/Fields".to_vec(),
                ObjectHandle::array(vec![indirect_cycle]),
            )]))
            .expect("indirect AcroForm allocation");
        indirect_catalog
            .replace_key(b"/AcroForm", indirect_acroform)
            .expect("install indirect-cycle AcroForm");
        AcroFormDocumentHelper::new_for_field_tree(&mut indirect_pdf)
            .expect("qpdf-compatible indirect cycle should terminate normally");
    }

    #[test]
    fn disable_digital_signatures_removes_a_raw_generation_signature_field() {
        let mut pdf = Pdf::empty().expect("empty PDF should open");
        let raw_field = pdf.get_object_handle_by_raw_identity(11, 65_535);
        raw_field.set_resolved(ObjectValue::Dictionary(
            [
                (b"/FT".to_vec(), ObjectHandle::name(b"Sig".to_vec())),
                (
                    b"/T".to_vec(),
                    ObjectHandle::string(b"raw-signature".to_vec()),
                ),
                (b"/Subtype".to_vec(), ObjectHandle::name(b"Widget".to_vec())),
                (
                    b"/Rect".to_vec(),
                    ObjectHandle::array(vec![
                        ObjectHandle::integer(0),
                        ObjectHandle::integer(0),
                        ObjectHandle::integer(10),
                        ObjectHandle::integer(10),
                    ]),
                ),
                (b"/V".to_vec(), ObjectHandle::dictionary(Vec::new())),
                (b"/SV".to_vec(), ObjectHandle::dictionary(Vec::new())),
                (b"/Lock".to_vec(), ObjectHandle::dictionary(Vec::new())),
            ]
            .into_iter()
            .collect(),
        ));

        let catalog = pdf.root_handle().expect("empty PDF has a catalog");
        let acroform = pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(vec![(
                b"/Fields".to_vec(),
                ObjectHandle::array(vec![raw_field.clone()]),
            )]))
            .expect("AcroForm allocation");
        let acroform_for_assertion = acroform.clone();
        catalog
            .replace_key(b"/AcroForm", acroform)
            .expect("install AcroForm");

        let mut helper = AcroFormDocumentHelper::new(&mut pdf).expect("field-tree helper");
        helper
            .disable_digital_signatures()
            .expect("raw signature field should be disabled");
        drop(helper);

        for key in [b"/FT".as_slice(), b"/V", b"/SV", b"/Lock"] {
            assert!(
                raw_field
                    .try_get_key(key)
                    .expect("signature key lookup")
                    .try_is_null()
                    .expect("signature key null check"),
                "qpdf removes {key:?} from a raw-generation signature field"
            );
        }
        let fields = acroform_for_assertion
            .try_get_key(b"/Fields")
            .expect("Fields lookup")
            .try_as_array()
            .expect("Fields array lookup")
            .expect("Fields must remain an array");
        assert!(
            fields.is_empty(),
            "the raw signature field must leave /Fields"
        );
    }

    #[test]
    fn field_tree_and_inherited_handle_routes_walk_kids_and_defaults() {
        let mut pdf = fixture("form-fields-and-annotations-with-defaults.pdf");
        let mut helper = AcroFormDocumentHelper::new(&mut pdf).expect("AcroForm helper");

        let fields = helper.fields().expect("field refs");
        assert!(fields.contains(&ObjectRef::new(5, 0)));
        assert!(fields.contains(&ObjectRef::new(11, 0)));
        let infos = helper.field_infos().expect("field infos");
        assert!(infos
            .iter()
            .any(|info| info.object_ref == ObjectRef::new(5, 0)));
        assert!(helper
            .top_level_fields()
            .expect("top fields")
            .contains(&ObjectRef::new(5, 0)));

        let acroform_ref = helper.ensure_acroform_ref().expect("existing AcroForm");
        assert_ne!(acroform_ref, ObjectRef::new(0, 0));

        let top = helper.pdf.get_object_handle(ObjectRef::new(5, 0));
        let mut copies = HashMap::new();
        let overrides = InheritedFieldOverrides {
            override_da: true,
            source_default_da: b"/Other 9 Tf".to_vec(),
            override_q: true,
            source_default_q: 2,
        };
        let copied = helper
            .copy_field_tree_with_overrides(&top, &mut copies, Some(&overrides), None)
            .expect("field tree copy");
        assert!(copied.object_ref().is_some());

        let added =
            ObjectHandle::dictionary(vec![(b"/FT".to_vec(), ObjectHandle::name(b"Tx".to_vec()))]);
        helper
            .add_form_fields(vec![added])
            .expect("append a field through the canonical array handle");
    }

    #[test]
    fn field_tree_copy_deduplicates_shared_kids_and_warns_on_unseen_parent() {
        let mut pdf = fixture("form-fields-and-annotations-with-defaults.pdf");
        let child = pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(Vec::new()))
            .expect("child field handle");
        let top = pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(vec![(
                b"/Kids".to_vec(),
                ObjectHandle::array(vec![child.clone(), child.clone()]),
            )]))
            .expect("top field handle");
        let unseen_parent = pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(Vec::new()))
            .expect("unseen parent handle");
        let orphan_parent = pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(vec![(
                b"/Parent".to_vec(),
                unseen_parent,
            )]))
            .expect("orphan field handle");

        let mut helper = AcroFormDocumentHelper::new_for_field_tree(&mut pdf)
            .expect("AcroForm field-tree helper");
        let mut copies = HashMap::new();
        let copied = helper
            .copy_field_tree(&top, &mut copies)
            .expect("shared-child field tree copy");
        let kids = copied
            .try_get_key(b"/Kids")
            .expect("copied Kids")
            .try_as_array()
            .expect("copied Kids array")
            .expect("copied Kids values");
        assert!(kids[0].is_same_object_as(&kids[1]));

        let mut copies = HashMap::new();
        helper
            .copy_field_tree(&orphan_parent, &mut copies)
            .expect("unseen-parent field tree warning is recoverable");
    }

    #[test]
    fn inherited_handle_routes_dereference_parent_values() {
        let mut pdf = fixture("form-fields-and-annotations-with-defaults.pdf");
        let parent = pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(vec![
                (
                    b"/DA".to_vec(),
                    ObjectHandle::string(b"/Helv 9 Tf".to_vec()),
                ),
                (b"/Q".to_vec(), ObjectHandle::integer(2)),
                (b"/T".to_vec(), ObjectHandle::string(b"Parent".to_vec())),
                (b"/FT".to_vec(), ObjectHandle::name(b"Tx".to_vec())),
            ]))
            .expect("parent field handle");
        let child = ObjectHandle::dictionary(vec![
            (b"/DA".to_vec(), ObjectHandle::null()),
            (b"/Q".to_vec(), ObjectHandle::null()),
            (b"/T".to_vec(), ObjectHandle::string(b"Child".to_vec())),
            (b"/Parent".to_vec(), parent),
        ]);

        let mut helper = AcroFormDocumentHelper::new(&mut pdf).expect("AcroForm helper");
        assert_eq!(
            helper
                .effective_field_appearance(&child)
                .expect("inherited appearance"),
            b"/Helv 9 Tf"
        );
        assert_eq!(
            helper
                .effective_field_quadding(&child)
                .expect("inherited quadding"),
            2
        );
        assert_eq!(
            helper
                .canonical_fully_qualified_name(child.clone())
                .expect("qualified name"),
            "Parent.Child"
        );
        assert_eq!(
            super::inherited_name(&child, b"/FT").expect("missing inherited name"),
            None
        );
    }

    #[test]
    fn acroform_defaults_resolve_an_indirect_default_appearance() {
        let mut pdf = indirect_default_appearance_pdf();
        let mut helper = AcroFormDocumentHelper::new(&mut pdf).expect("AcroForm helper");

        assert_eq!(
            helper
                .canonical_acroform_defaults()
                .expect("AcroForm defaults")
                .default_appearance,
            b"/Helv 11 Tf"
        );
    }

    #[test]
    fn field_info_walk_skips_a_pure_widget_child() {
        let mut pdf = fixture("acroform-sig-parent-pure-widget-kid.pdf");
        let mut helper = AcroFormDocumentHelper::new(&mut pdf).expect("AcroForm helper");
        let infos = helper.field_infos().expect("field infos");
        assert!(infos
            .iter()
            .any(|info| info.object_ref == ObjectRef::new(4, 0)));
        assert!(!infos
            .iter()
            .any(|info| info.object_ref == ObjectRef::new(5, 0)));
    }

    #[test]
    fn renaming_a_warm_field_keeps_its_cached_name() {
        let mut pdf = fixture("form-fields-and-annotations-with-defaults.pdf");
        for field_ref in [ObjectRef::new(3, 0), ObjectRef::new(4, 0)] {
            let field = pdf.get_object_handle(field_ref);
            field.try_is_scalar().expect("field dictionary");
            field
                .replace_key(b"/T", ObjectHandle::string(b"same".to_vec()))
                .expect("set initial shared field name");
        }

        let mut helper = AcroFormDocumentHelper::new(&mut pdf).expect("AcroForm helper");
        let shared: BTreeSet<_> = [ObjectRef::new(3, 0), ObjectRef::new(4, 0)]
            .into_iter()
            .collect();
        assert_eq!(
            helper
                .get_fields_with_qualified_name("same")
                .expect("shared name lookup"),
            shared
        );

        // qpdf 12.4.4's setFormFieldName traverses the renamed field again
        // (`QPDFAcroFormDocumentHelper.cc:216-220`); a field the cache
        // already holds is reported as a loop, so the cached name stays.
        helper
            .set_form_field_name(ObjectRef::new(3, 0), "renamed")
            .expect("rename one field");
        assert_eq!(
            helper
                .get_fields_with_qualified_name("same")
                .expect("old name lookup"),
            shared
        );
        assert!(helper
            .get_fields_with_qualified_name("renamed")
            .expect("new name lookup")
            .is_empty());
        drop(helper);
        let field = pdf.get_object_handle(ObjectRef::new(3, 0));
        assert_eq!(
            field
                .try_get_key(b"/T")
                .expect("field dictionary")
                .try_as_string()
                .expect("string"),
            Some(b"renamed".to_vec())
        );
        assert!(pdf.get_warnings().entries().iter().any(|warning| warning
            .get_message_detail()
            .ends_with(b"loop detected while traversing /AcroForm")));
    }

    #[test]
    fn foreign_default_appearance_warning_sink_failure_propagates() {
        let mut pdf = fixture("form-fields-and-annotations-with-defaults.pdf");
        let field = pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(vec![(
                b"/DA".to_vec(),
                ObjectHandle::string(b"/F1 12 Tf <0g>".to_vec()),
            )]))
            .expect("field handle");
        let logger = Logger::create();
        logger.set_warn(Some(crate::PipelineHandle::new(FailingWarningSink)));
        pdf.set_logger(logger);

        let mut helper = AcroFormDocumentHelper::new(&mut pdf).expect("AcroForm helper");
        let mut renames = crate::resource_replacer::ResourceRenames::new();
        renames
            .entry(b"Font".to_vec())
            .or_default()
            .insert(b"F1".to_vec(), b"F2".to_vec());
        let error = helper
            .adjust_foreign_field_resources(
                &field,
                &ForeignResourcePlan {
                    destination_resources: ObjectHandle::dictionary(Vec::new()),
                    renames,
                },
            )
            .expect_err("the parser warning sink failure must cross the DA remap boundary");
        assert!(matches!(
            error,
            crate::Error::System(message) if message == "acroform warning sink failed"
        ));
    }

    #[test]
    fn foreign_default_appearance_container_eof_warning_uses_qpdf_text() {
        let mut pdf = fixture("form-fields-and-annotations-with-defaults.pdf");
        let field = pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(vec![(
                b"/DA".to_vec(),
                ObjectHandle::string(b"/F1 12 Tf [".to_vec()),
            )]))
            .expect("field handle");
        let warnings = Arc::new(Mutex::new(Vec::new()));
        let logger = Logger::create();
        logger.set_warn(Some(crate::PipelineHandle::new(RecordingWarningSink(
            Arc::clone(&warnings),
        ))));
        pdf.set_logger(logger);

        let mut helper = AcroFormDocumentHelper::new(&mut pdf).expect("AcroForm helper");
        let mut renames = crate::resource_replacer::ResourceRenames::new();
        renames
            .entry(b"Font".to_vec())
            .or_default()
            .insert(b"F1".to_vec(), b"F2".to_vec());
        helper
            .adjust_foreign_field_resources(
                &field,
                &ForeignResourcePlan {
                    destination_resources: ObjectHandle::dictionary(Vec::new()),
                    renames,
                },
            )
            .expect("a successful re-warning keeps the DA adjustment non-fatal");

        let warning_bytes = warnings.lock().expect("acroform warning trace lock");
        let warnings = String::from_utf8_lossy(&warning_bytes);
        assert!(
            warnings.contains("object ")
                && warnings.contains(" stream ")
                && warnings.contains("(content, offset 11): parse error while reading object"),
            "qpdf's exact /DA parser warning must be delivered: {warnings}"
        );
    }

    #[test]
    fn foreign_default_appearance_integer_overflow_warns_and_keeps_parsing() {
        let mut pdf = fixture("form-fields-and-annotations-with-defaults.pdf");
        let field = pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(vec![(
                b"/DA".to_vec(),
                ObjectHandle::string(b"/F1 12 Tf 999999999999999999999999".to_vec()),
            )]))
            .expect("field handle");
        let warnings = Arc::new(Mutex::new(Vec::new()));
        let logger = Logger::create();
        logger.set_warn(Some(crate::PipelineHandle::new(RecordingWarningSink(
            Arc::clone(&warnings),
        ))));
        pdf.set_logger(logger);

        let mut helper = AcroFormDocumentHelper::new(&mut pdf).expect("AcroForm helper");
        let mut renames = crate::resource_replacer::ResourceRenames::new();
        renames
            .entry(b"Font".to_vec())
            .or_default()
            .insert(b"F1".to_vec(), b"F2".to_vec());
        helper
            .adjust_foreign_field_resources(
                &field,
                &ForeignResourcePlan {
                    destination_resources: ObjectHandle::dictionary(Vec::new()),
                    renames,
                },
            )
            .expect("an integer overflow is a parser warning");

        // qpdf 12's parser turns the conversion failure into a warning and
        // keeps parsing (`QPDFParser.cc:161-176`), so the /DA catch is not
        // reached.
        let warning_bytes = warnings.lock().expect("acroform warning trace lock");
        let warnings = String::from_utf8_lossy(&warning_bytes);
        assert!(
            warnings.contains("treating object as null because of error during parsing: overflow/underflow converting 999999999999999999999999 to 64-bit integer")
                && !warnings.contains("Unable to parse /DA:"),
            "qpdf's parser warning must be delivered: {warnings}"
        );
    }

    #[test]
    fn foreign_default_appearance_uses_destination_temp_stream_for_detached_field() {
        let mut pdf = fixture("form-fields-and-annotations-with-defaults.pdf");
        let field = ObjectHandle::dictionary(vec![(
            b"/DA".to_vec(),
            ObjectHandle::string(b"/F1 12 Tf [".to_vec()),
        )]);
        let mut helper = AcroFormDocumentHelper::new(&mut pdf).expect("AcroForm helper");
        let mut renames = crate::resource_replacer::ResourceRenames::new();
        renames
            .entry(b"Font".to_vec())
            .or_default()
            .insert(b"F1".to_vec(), b"F2".to_vec());
        helper
            .adjust_foreign_field_resources(
                &field,
                &ForeignResourcePlan {
                    destination_resources: ObjectHandle::dictionary(Vec::new()),
                    renames,
                },
            )
            .expect("destination-owned /DA parsing should remain non-fatal");
    }
}
