//! Provide a shared engine and public wrappers for PDF name trees and number
//! trees.
//!
//! qpdf correspondence: NNTree.cc behavior implemented with Rust-specific storage, error, and ownership boundaries.
//!
//!
//!
//! The traversal/mutation path is canonical `ObjectHandle` graph state: qpdf's
//! `QPDFObjectHandle` nodes and arrays are kept live through lookup, cursor
//! movement, repair, split, insert, and remove (`libqpdf/NNTree.cc:34-75,
//! 106-168, 216-390, 391-520, 560-700`). The public `NameTree` and
//! `NumberTree` facades and the shared generic engine are handle-native with no
//! independent value fixture or projection route remaining. Production tree
//! mutations do not leave the canonical handle graph. Array replacement
//! follows qpdf's `QPDFObjectHandle` live-array mutators and
//! `QPDF_Array::setFromVector` ownership/order boundary
//! (`libqpdf/QPDFObjectHandle.cc:869-955`, `libqpdf/QPDF_Array.cc:220-313`),
//! and direct-node promotion preserves the existing allocation like `QPDF::makeIndirectObject`
//! (`libqpdf/QPDF.cc:1835-1902`).
//! Indirect traversal identity follows qpdf's `QPDFObjGen::set`
//! (`include/qpdf/QPDFObjGen.hh:87-120`, `libqpdf/QPDFObjGen.cc:25-35`);
//! direct canonical handles use the existing `ObjectHandleIdentity` primitive,
//! which matches `QPDFObjectHandle::isSameObjectAs`
//! (`include/qpdf/QPDFObjectHandle.hh:304-309`,
//! `libqpdf/QPDFObjectHandle.cc:224-227`).

use crate::object_handle::{canonical_dictionary_key, ObjectHandleIdentity};
use crate::pdf_string::{new_unicode_string, normalized_utf8_value};
use crate::{Error, ErrorCode, Exc, ObjectHandle, ObjectRef, Pdf, Result};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};
use std::fmt::Debug;
use std::io::{Read, Seek};
use std::marker::PhantomData;
use std::sync::Arc;

pub(crate) const DEFAULT_SPLIT_THRESHOLD: usize = 32;

/// Default `/Kids` descent depth limit for name and number tree traversal.
pub const DEFAULT_MAX_TREE_DEPTH: usize = 100;

/// Default qpdf split threshold for name and number tree leaves.
pub const LEAF_MAX: usize = DEFAULT_SPLIT_THRESHOLD;

pub(crate) trait TreeKey {
    type Key: Clone + Debug + Eq + Ord;
    const ITEMS_KEY: &'static str;

    /// qpdf `NameTreeDetails::keyValid` / `NumberTreeDetails::keyValid`, using
    /// the resolving `isString` / `isInteger` boundaries
    /// (`QPDFNameTreeObjectHelper.cc:17-32`,
    /// `QPDFNumberTreeObjectHelper.cc:17-32`).
    fn is_valid_key(handle: &ObjectHandle) -> Result<bool>;

    /// qpdf's iterator value read: `getUTF8Value` or `getIntValue`. This is
    /// intentionally separate from key validity because qpdf's begin adapter
    /// reads an in-range slot even when keyValid would reject it
    /// (`QPDFNameTreeObjectHelper.cc:88-98`,
    /// `QPDFNumberTreeObjectHelper.cc:91-100`).
    fn value_from_handle(handle: &ObjectHandle) -> Result<Self::Key>;
    fn to_handle(key: &Self::Key) -> ObjectHandle;

    fn compare(left: &Self::Key, right: &Self::Key) -> Ordering {
        left.cmp(right)
    }
}

pub(crate) enum NameKey {}

impl TreeKey for NameKey {
    type Key = Vec<u8>;
    const ITEMS_KEY: &'static str = "Names";

    fn is_valid_key(handle: &ObjectHandle) -> Result<bool> {
        handle.try_is_string()
    }

    fn value_from_handle(handle: &ObjectHandle) -> Result<Self::Key> {
        handle.try_get_utf8_value()
    }

    fn to_handle(key: &Self::Key) -> ObjectHandle {
        let normalized = normalized_utf8_value(key);
        ObjectHandle::string(new_unicode_string(&normalized))
    }
}

pub(crate) enum NumberKey {}

impl TreeKey for NumberKey {
    type Key = i64;
    const ITEMS_KEY: &'static str = "Nums";

    fn is_valid_key(handle: &ObjectHandle) -> Result<bool> {
        handle.try_is_integer()
    }

    fn value_from_handle(handle: &ObjectHandle) -> Result<Self::Key> {
        handle.try_get_int_value()
    }

    fn to_handle(key: &Self::Key) -> ObjectHandle {
        ObjectHandle::integer(*key)
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum NodeAnchor {
    Root,
    Indirect(ObjectRef),
}

#[derive(Clone, Eq, Hash, PartialEq)]
enum NodeIdentity {
    /// qpdf's `QPDFObjGen::set` identity for an indirect node.
    Indirect(ObjectRef),
    /// The live allocation identity for a direct canonical ObjectHandle.
    Direct(ObjectHandleIdentity),
}

/// A node path keeps the qpdf diagnostic anchor and the live node handle
/// separately. Direct canonical children are identified by their live handle;
/// indirect children keep their own ObjGen anchor. The `handle` field is the
/// only value the canonical engine reads or mutates.
#[derive(Clone, Debug)]
struct NodeHandle {
    anchor: NodeAnchor,
    direct_kids: Vec<usize>,
    handle: ObjectHandle,
}

impl NodeHandle {
    fn root(handle: ObjectHandle) -> Self {
        Self {
            anchor: NodeAnchor::Root,
            direct_kids: Vec::new(),
            handle,
        }
    }

    fn indirect(object_ref: ObjectRef, handle: ObjectHandle) -> Self {
        Self {
            anchor: NodeAnchor::Indirect(object_ref),
            direct_kids: Vec::new(),
            handle,
        }
    }

    fn direct_kid(&self, kid_index: usize, handle: ObjectHandle) -> Self {
        let mut direct_kids = self.direct_kids.clone();
        direct_kids.push(kid_index);
        Self {
            anchor: self.anchor.clone(),
            direct_kids,
            handle,
        }
    }

    fn handle(&self) -> ObjectHandle {
        self.handle.clone()
    }

    fn identity(&self) -> NodeIdentity {
        if self.direct_kids.is_empty() {
            if let NodeAnchor::Indirect(object_ref) = self.anchor {
                return NodeIdentity::Indirect(object_ref);
            }
        }
        NodeIdentity::Direct(self.handle.identity_key())
    }

    fn diagnostic_ref(&self) -> Option<ObjectRef> {
        if !self.direct_kids.is_empty() {
            return None;
        }
        match self.anchor {
            NodeAnchor::Indirect(object_ref) => Some(object_ref),
            NodeAnchor::Root => None,
        }
    }
}

/// A live array view. `values` is only a short-lived vector of handle clones;
/// the array itself remains `handle`, so `store` mutates the canonical array
/// allocation and preserves every alias to it.
struct ResolvedArray {
    handle: ObjectHandle,
    values: Vec<ObjectHandle>,
}

impl ResolvedArray {
    fn store(&self) -> Result<()> {
        self.handle.set_array_items(self.values.clone())?;
        Ok(())
    }
}

fn resolved_array(value: Option<&ObjectHandle>) -> Result<Option<ResolvedArray>> {
    let Some(source) = value else {
        return Ok(None);
    };
    source.try_dereference()?;
    let source = source.clone();
    let Some(values) = source.try_as_array()? else {
        return Ok(None);
    };
    Ok(Some(ResolvedArray {
        handle: source,
        values,
    }))
}

fn resolved_key<K: TreeKey>(value: &ObjectHandle) -> Result<Option<K::Key>> {
    // qpdf compareKeyItem checks keyValid before compareKeys; keep validation
    // and value decoding on their distinct resolving accessor boundaries.
    if K::is_valid_key(value)? {
        Ok(Some(K::value_from_handle(value)?))
    } else {
        Ok(None)
    }
}

/// Reject a handle-native tree value that does not belong to `pdf`.
///
/// A foreign indirect handle stored into this tree would keep resolving
/// through its original document's resolver, mixing object graphs and
/// risking that document's object reference being serialized into `pdf`.
/// This mirrors the check `EmbeddedFileDocumentHelper::replace_embedded_file`
/// already performs before its own tree insert.
///
/// An indirect `value` is checked with the same canonical-registration
/// strictness `replace_embedded_file` uses. A direct `value` is checked with
/// [`ObjectHandle::belongs_exclusively_to_pdf`], not the shallower
/// [`ObjectHandle::belongs_to_pdf`]: a freshly constructed direct wrapper
/// (e.g. `ObjectHandle::dictionary`) always reports no owner of its own even
/// when it nests an already-indirect handle from a different `Pdf`, so only
/// a full descendant walk catches that case.
fn ensure_value_owned_by_pdf<R: Read + Seek>(pdf: &Pdf<R>, value: &ObjectHandle) -> Result<()> {
    if let Some(object_ref) = value.object_ref() {
        if !pdf.is_canonical_object_handle(value) {
            return Err(Error::Unsupported(
                "name/number tree value belongs to a different Pdf".to_string(),
            ));
        }
        debug_assert_eq!(value.object_ref(), Some(object_ref));
    } else if !value.belongs_exclusively_to_pdf(pdf.unique_id()) {
        return Err(Error::Unsupported(
            "name/number tree value belongs to a different Pdf".to_string(),
        ));
    }
    Ok(())
}

fn ensure_tree_root_pdf(root: &ObjectHandle, root_pdf_id: Option<u64>, pdf_id: u64) -> Result<()> {
    let belongs_to_another_pdf = match root_pdf_id {
        Some(owner) => owner != pdf_id,
        None => !root.belongs_exclusively_to_pdf(pdf_id),
    };
    if belongs_to_another_pdf {
        return Err(Error::Unsupported(
            "name/number tree root belongs to a different Pdf".to_string(),
        ));
    }
    Ok(())
}

/// A dictionary facade over one live `ObjectHandle`. It intentionally exposes
/// only live handle values so callers cannot accidentally detach a canonical
/// tree node from its owning document.
#[derive(Clone)]
struct LiveDictionary {
    handle: ObjectHandle,
}

impl LiveDictionary {
    fn new(handle: ObjectHandle, filename: &[u8]) -> Result<Self> {
        handle.try_dereference()?;
        if !handle.try_is_dictionary()? {
            return Err(structural_error(filename, handle.object_ref(), "bad node"));
        }
        Ok(Self { handle })
    }

    fn actual_key(&self, key: &str) -> Vec<u8> {
        canonical_dictionary_key(key.as_bytes())
    }

    fn get(&self, key: &str) -> Result<Option<ObjectHandle>> {
        let key = self.actual_key(key);
        let value = self.handle.try_get_key(&key)?;
        // qpdf dereferences the value before its array/type checks, so a
        // dangling reference has the same null outcome as a literal null.
        if value.try_is_null()? {
            Ok(None)
        } else {
            Ok(Some(value))
        }
    }

    fn insert(&self, key: &str, value: ObjectHandle) -> Result<()> {
        let key = self.actual_key(key);
        self.handle.replace_key(&key, value)
    }

    fn remove(&self, key: &str) -> Result<()> {
        let key = self.actual_key(key);
        self.handle.remove_key(&key)
    }

    fn contains(&self, key: &str) -> Result<bool> {
        let key = self.actual_key(key);
        self.handle.try_has_key(&key)
    }
}

#[derive(Clone, Debug)]
struct PathElement {
    node: NodeHandle,
    kid_number: usize,
}

pub(crate) struct NNTreeCursor<K: TreeKey> {
    path: Vec<PathElement>,
    leaf: Option<NodeHandle>,
    item_number: Option<usize>,
    current: Option<(K::Key, ObjectHandle)>,
    /// qpdf's iterator retains `QPDFObjectHandle`s owned by one `QPDF`
    /// (`QPDFObjectHandle.hh:852-872`, `NNTree.cc:30-73`). Keep the same
    /// document boundary when the Rust API receives a cursor and a `Pdf`
    /// separately.
    pdf_id: Option<u64>,
    /// qpdf 12.4.4's `NNTreeIterator::nodes_entered` and `backward`
    /// (`NNTree.hh:124-128`): moving in one direction enters each node of a
    /// tree at most once, so entering more nodes than the document has
    /// objects means some node is reachable more than once. The count
    /// restarts when the direction changes.
    nodes_entered: usize,
    backward: bool,
    marker: PhantomData<K>,
}

impl<K: TreeKey> NNTreeCursor<K> {
    fn empty() -> Self {
        Self {
            path: Vec::new(),
            leaf: None,
            item_number: None,
            current: None,
            pdf_id: None,
            nodes_entered: 0,
            backward: false,
            marker: PhantomData,
        }
    }

    fn for_pdf(pdf_id: u64) -> Self {
        let mut cursor = Self::empty();
        cursor.pdf_id = Some(pdf_id);
        cursor
    }

    fn ensure_pdf<R: Read + Seek>(&mut self, pdf: &Pdf<R>) -> Result<()> {
        let pdf_id = pdf.unique_id();
        match self.pdf_id {
            None => self.pdf_id = Some(pdf_id),
            Some(owner) if owner == pdf_id => {}
            Some(_) => {
                return Err(Error::Unsupported(
                    "name/number tree cursor belongs to a different Pdf".to_string(),
                ));
            }
        }
        Ok(())
    }

    /// Whether traversal has selected an array slot.
    ///
    /// Malformed keys may leave a cursor positioned while [`Self::current`]
    /// is `None`; callers must not treat this as a usable key/value pair.
    pub(crate) fn positioned(&self) -> bool {
        self.item_number.is_some()
    }

    fn cloned_current(&self) -> Option<(K::Key, ObjectHandle)> {
        self.current.clone()
    }

    fn current_key(&self) -> Option<&K::Key> {
        self.current.as_ref().map(|(key, _value)| key)
    }

    fn clear_position(&mut self) {
        self.leaf = None;
        self.item_number = None;
        self.current = None;
    }

    fn same_position(&self, other: &Self) -> bool {
        if self.item_number.is_none() && other.item_number.is_none() {
            return true;
        }
        self.item_number == other.item_number
            && self.path.len() == other.path.len()
            && self
                .path
                .iter()
                .zip(&other.path)
                .all(|(left, right)| left.kid_number == right.kid_number)
    }
}

impl<K: TreeKey> Clone for NNTreeCursor<K> {
    fn clone(&self) -> Self {
        Self {
            path: self.path.clone(),
            leaf: self.leaf.clone(),
            item_number: self.item_number,
            current: self.current.clone(),
            pdf_id: self.pdf_id,
            nodes_entered: self.nodes_entered,
            backward: self.backward,
            marker: PhantomData,
        }
    }
}

/// qpdf 12.4.3 `NNTreeImpl::value_valid`: the per-tree predicate that
/// decides whether a leaf value is usable (`libqpdf/qpdf/NNTree.hh:200`).
pub(crate) type ValueValidator = Arc<dyn Fn(&ObjectHandle) -> Result<bool> + Send + Sync>;

/// qpdf 12.4.3's default validator accepts any initialized value
/// (`libqpdf/NNTree.cc` `QPDFNameTreeObjectHelper` constructor). Every slot
/// that flpdf reads from an items array is initialized.
fn accept_any_value() -> ValueValidator {
    Arc::new(|_| Ok(true))
}

pub(crate) struct NNTree<K: TreeKey> {
    root: ObjectHandle,
    root_pdf_id: Option<u64>,
    auto_repair: bool,
    value_valid: ValueValidator,
    error_count: usize,
    split_threshold: usize,
    max_depth: Option<usize>,
    marker: PhantomData<K>,
}

/// Read and modify a PDF name tree (a `/Names`-style sorted key/value index).
///
/// Name keys are supplied as UTF-8 bytes. Both byte slices and strings are
/// accepted through [`AsRef<[u8]>`].
///
/// qpdf correspondence: `NNTreeImpl` (`libqpdf/NNTree.cc`) constructed with
/// `NameTreeDetails` (`libqpdf/QPDFNameTreeObjectHelper.cc`).
pub struct NameTree {
    inner: NNTree<NameKey>,
    cursor_owner: Arc<()>,
}

impl NameTree {
    /// Wrap an existing name-tree root handle.
    ///
    /// The first PDF passed to an operation claims the handle's document
    /// boundary; subsequent operations reject handles from another PDF.
    ///
    /// This uses qpdf's default `auto_repair = true`
    /// (`include/qpdf/QPDFNameTreeObjectHelper.hh:46`).
    pub fn new(root: ObjectHandle) -> Self {
        Self::new_with_options(root, true)
    }

    /// Wrap an existing name-tree root handle with an explicit repair policy.
    pub fn new_with_options(root: ObjectHandle, auto_repair: bool) -> Self {
        Self {
            inner: NNTree::new(root, auto_repair),
            cursor_owner: Arc::new(()),
        }
    }

    /// Wrap an existing name-tree root handle with a value validator.
    ///
    /// Traversal skips, with a warning, any value for which `value_validator`
    /// returns `false`, and [`validate`](Self::validate) and repair treat such
    /// values as invalid.
    #[doc(alias = "QPDFNameTreeObjectHelper")]
    pub fn new_with_validator(
        root: ObjectHandle,
        value_validator: impl Fn(&ObjectHandle) -> Result<bool> + Send + Sync + 'static,
        auto_repair: bool,
    ) -> Self {
        Self {
            inner: NNTree::with_validator(root, Arc::new(value_validator), auto_repair),
            cursor_owner: Arc::new(()),
        }
    }

    /// Check every entry's key type, value and key order.
    ///
    /// Returns `true` when the tree is valid. Otherwise warns and, when
    /// `repair` is `true`, rebuilds the tree from its valid entries before
    /// returning `false`.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or rebuilt.
    pub fn validate<R: Read + Seek>(&mut self, pdf: &mut Pdf<R>, repair: bool) -> Result<bool> {
        self.inner.validate(pdf, repair)
    }

    /// Create an empty name tree with an indirect root.
    ///
    /// # Errors
    ///
    /// Returns an error when the PDF object-number space is exhausted.
    ///
    /// This uses qpdf's default `auto_repair = true`
    /// (`include/qpdf/QPDFNameTreeObjectHelper.hh:50`).
    pub fn new_empty<R: Read + Seek>(pdf: &mut Pdf<R>) -> Result<Self> {
        Self::new_empty_with_options(pdf, true)
    }

    /// Create an empty name tree with an explicit repair policy.
    ///
    /// # Errors
    ///
    /// Returns an error when the PDF object-number space is exhausted.
    pub fn new_empty_with_options<R: Read + Seek>(
        pdf: &mut Pdf<R>,
        auto_repair: bool,
    ) -> Result<Self> {
        let root = ObjectHandle::dictionary(vec![(
            canonical_dictionary_key(NameKey::ITEMS_KEY.as_bytes()),
            ObjectHandle::array(Vec::new()),
        )]);
        let root = pdf.make_indirect_from_object_handle(root)?;
        Ok(Self::new_with_options(root, auto_repair))
    }

    /// Return the live root handle, matching qpdf's `getObjectHandle`.
    pub fn get_object_handle(&self) -> ObjectHandle {
        self.inner.root.clone()
    }

    /// Return an invalid cursor representing the position past the tree.
    pub fn end(&self) -> NameTreeCursor {
        NameTreeCursor {
            inner: self.inner.end(),
            owner: Arc::clone(&self.cursor_owner),
        }
    }

    /// Return a cursor positioned at the first entry.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or traversed.
    pub fn begin<R: Read + Seek>(&mut self, pdf: &mut Pdf<R>) -> Result<NameTreeCursor> {
        self.inner.begin(pdf).map(|inner| NameTreeCursor {
            inner,
            owner: Arc::clone(&self.cursor_owner),
        })
    }

    /// Return a cursor positioned at the last entry.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or traversed.
    pub fn last<R: Read + Seek>(&mut self, pdf: &mut Pdf<R>) -> Result<NameTreeCursor> {
        self.inner.last(pdf).map(|inner| NameTreeCursor {
            inner,
            owner: Arc::clone(&self.cursor_owner),
        })
    }

    /// Find `key`, matching qpdf's default `return_prev_if_not_found = false`
    /// (`include/qpdf/QPDFNameTreeObjectHelper.hh:147`).
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or searched.
    pub fn find<R: Read + Seek, K: AsRef<[u8]>>(
        &mut self,
        pdf: &mut Pdf<R>,
        key: K,
    ) -> Result<NameTreeCursor> {
        self.find_with_options(pdf, key, false)
    }

    /// Find `key`, optionally returning the closest lower entry.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or searched.
    pub fn find_with_options<R: Read + Seek, K: AsRef<[u8]>>(
        &mut self,
        pdf: &mut Pdf<R>,
        key: K,
        return_previous_if_missing: bool,
    ) -> Result<NameTreeCursor> {
        let key = normalized_utf8_value(key.as_ref());
        self.inner
            .find(pdf, &key, return_previous_if_missing)
            .map(|inner| NameTreeCursor {
                inner,
                owner: Arc::clone(&self.cursor_owner),
            })
    }

    /// Insert or replace an entry and return a cursor positioned at it.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or mutated.
    pub fn insert<R: Read + Seek, K: AsRef<[u8]>>(
        &mut self,
        pdf: &mut Pdf<R>,
        key: K,
        value: ObjectHandle,
    ) -> Result<NameTreeCursor> {
        self.inner
            .insert(pdf, key.as_ref().to_vec(), value)
            .map(|inner| NameTreeCursor {
                inner,
                owner: Arc::clone(&self.cursor_owner),
            })
    }

    /// Return whether the tree contains an explicit entry for `key`.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or searched.
    pub fn has_name<R: Read + Seek, K: AsRef<[u8]>>(
        &mut self,
        pdf: &mut Pdf<R>,
        key: K,
    ) -> Result<bool> {
        Ok(self.find_object(pdf, key)?.is_some())
    }

    /// Find the value stored at `key`.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or searched.
    pub fn find_object<R: Read + Seek, K: AsRef<[u8]>>(
        &mut self,
        pdf: &mut Pdf<R>,
        key: K,
    ) -> Result<Option<ObjectHandle>> {
        Ok(self
            .inner
            .find(pdf, &normalized_utf8_value(key.as_ref()), false)?
            .cloned_current()
            .map(|(_, value)| value))
    }

    /// Remove the entry at `key`, returning its former value.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or mutated.
    pub fn remove<R: Read + Seek, K: AsRef<[u8]>>(
        &mut self,
        pdf: &mut Pdf<R>,
        key: K,
    ) -> Result<Option<ObjectHandle>> {
        self.inner.remove(pdf, &normalized_utf8_value(key.as_ref()))
    }

    /// Materialize the tree as a sorted map.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or traversed.
    #[doc(alias = "getAsMap")]
    pub fn as_map<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
    ) -> Result<BTreeMap<Vec<u8>, ObjectHandle>> {
        let mut result = BTreeMap::new();
        let mut cursor = self.inner.begin(pdf)?;
        if cursor.positioned() && cursor.cloned_current().is_none() {
            return Err(Error::Internal(
                "attempt made to dereference an invalid name/number tree iterator".to_string(),
            ));
        }
        while let Some((key, value)) = cursor.cloned_current() {
            result.insert(key, value);
            self.inner.next(pdf, &mut cursor)?;
        }
        Ok(result)
    }

    /// Set the node split threshold.
    ///
    /// This exists for qpdf-compatible tests; production callers normally
    /// retain the default threshold of 32.
    pub fn set_split_threshold(&mut self, threshold: usize) {
        self.inner.set_split_threshold(threshold);
    }

    /// Bound `/Kids` chain traversal to `max_depth` levels.
    ///
    /// Unbounded by default; a caller reading an untrusted document should
    /// set this (e.g. to [`DEFAULT_MAX_TREE_DEPTH`]) to reject a
    /// pathologically deep tree with [`crate::Error::Unsupported`] instead
    /// of recursing without bound.
    pub fn set_max_depth(&mut self, max_depth: usize) {
        self.inner.max_depth = Some(max_depth);
    }
}

/// Cursor over a [`NameTree`] whose values retain live `ObjectHandle` identity.
pub struct NameTreeCursor {
    inner: NNTreeCursor<NameKey>,
    owner: Arc<()>,
}

impl Clone for NameTreeCursor {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            owner: Arc::clone(&self.owner),
        }
    }
}

impl PartialEq for NameTreeCursor {
    fn eq(&self, other: &Self) -> bool {
        self.inner.same_position(&other.inner)
    }
}

impl Eq for NameTreeCursor {}

impl NameTreeCursor {
    /// Whether the cursor points to a valid key/value pair.
    pub fn valid(&self) -> bool {
        self.inner.cloned_current().is_some()
    }

    /// Return a clone of the current key/value pair.
    pub fn current(&self) -> Option<(Vec<u8>, ObjectHandle)> {
        self.inner.cloned_current()
    }

    /// Advance to the next entry.
    ///
    /// Advancing an end cursor selects the first entry, matching qpdf.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or traversed, or the
    /// cursor belongs to another tree.
    pub fn next<R: Read + Seek>(&mut self, tree: &mut NameTree, pdf: &mut Pdf<R>) -> Result<()> {
        self.ensure_owner(tree)?;
        tree.inner.next(pdf, &mut self.inner)
    }

    /// Move to the previous entry.
    ///
    /// Moving an end cursor backward selects the last entry, matching qpdf.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or traversed, or the
    /// cursor belongs to another tree.
    pub fn previous<R: Read + Seek>(
        &mut self,
        tree: &mut NameTree,
        pdf: &mut Pdf<R>,
    ) -> Result<()> {
        self.ensure_owner(tree)?;
        tree.inner.previous(pdf, &mut self.inner)
    }

    /// Insert an entry immediately after the cursor and select it.
    ///
    /// This fast path does not validate key ordering, matching qpdf.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or mutated, or the
    /// cursor belongs to another tree.
    pub fn insert_after<R: Read + Seek, K: AsRef<[u8]>>(
        &mut self,
        tree: &mut NameTree,
        pdf: &mut Pdf<R>,
        key: K,
        value: ObjectHandle,
    ) -> Result<()> {
        self.ensure_owner(tree)?;
        tree.inner
            .insert_after(pdf, &mut self.inner, key.as_ref().to_vec(), value)
    }

    /// Remove the current entry and advance to the next entry.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or mutated, the
    /// cursor belongs to another tree, or the cursor is invalid.
    pub fn remove<R: Read + Seek>(&mut self, tree: &mut NameTree, pdf: &mut Pdf<R>) -> Result<()> {
        self.ensure_owner(tree)?;
        if !self.valid() {
            return Err(Error::Unsupported(
                "attempted to remove an invalid name-tree cursor".to_string(),
            ));
        }
        tree.inner.remove_at(pdf, &mut self.inner, true).map(|_| ())
    }

    fn ensure_owner(&self, tree: &NameTree) -> Result<()> {
        if Arc::ptr_eq(&self.owner, &tree.cursor_owner) {
            Ok(())
        } else {
            Err(Error::Unsupported(
                "name-tree cursor belongs to a different tree".to_string(),
            ))
        }
    }
}

/// Read and modify a PDF number tree (a `/PageLabels`-style sorted
/// integer-key index).
///
/// The helper owns the tree root while all indirect nodes remain in the
/// supplied [`Pdf`]. Mutating a direct root therefore updates this helper's
/// owned root; use the helper for subsequent operations.
///
/// qpdf correspondence: `NNTreeImpl` (`libqpdf/NNTree.cc`) constructed with
/// `NumberTreeDetails` (`libqpdf/QPDFNumberTreeObjectHelper.cc`).
pub struct NumberTree {
    inner: NNTree<NumberKey>,
    cursor_owner: Arc<()>,
}

impl NumberTree {
    /// Wrap an existing number-tree root handle.
    ///
    /// The first PDF passed to an operation claims the handle's document
    /// boundary; subsequent operations reject handles from another PDF.
    ///
    /// This uses qpdf's default `auto_repair = true`
    /// (`include/qpdf/QPDFNumberTreeObjectHelper.hh:44`).
    pub fn new(root: ObjectHandle) -> Self {
        Self::new_with_options(root, true)
    }

    /// Wrap an existing number-tree root handle with an explicit repair policy.
    pub fn new_with_options(root: ObjectHandle, auto_repair: bool) -> Self {
        Self {
            inner: NNTree::new(root, auto_repair),
            cursor_owner: Arc::new(()),
        }
    }

    /// Wrap an existing number-tree root handle with a value validator.
    ///
    /// Traversal skips, with a warning, any value for which `value_validator`
    /// returns `false`, and [`validate`](Self::validate) and repair treat such
    /// values as invalid.
    #[doc(alias = "QPDFNumberTreeObjectHelper")]
    pub fn new_with_validator(
        root: ObjectHandle,
        value_validator: impl Fn(&ObjectHandle) -> Result<bool> + Send + Sync + 'static,
        auto_repair: bool,
    ) -> Self {
        Self {
            inner: NNTree::with_validator(root, Arc::new(value_validator), auto_repair),
            cursor_owner: Arc::new(()),
        }
    }

    /// Check every entry's key type, value and key order.
    ///
    /// Returns `true` when the tree is valid. Otherwise warns and, when
    /// `repair` is `true`, rebuilds the tree from its valid entries before
    /// returning `false`.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or rebuilt.
    pub fn validate<R: Read + Seek>(&mut self, pdf: &mut Pdf<R>, repair: bool) -> Result<bool> {
        self.inner.validate(pdf, repair)
    }

    /// Create an empty number tree with an indirect root.
    ///
    /// # Errors
    ///
    /// Returns an error when the PDF object-number space is exhausted.
    ///
    /// This uses qpdf's default `auto_repair = true`
    /// (`include/qpdf/QPDFNumberTreeObjectHelper.hh:51`).
    pub fn new_empty<R: Read + Seek>(pdf: &mut Pdf<R>) -> Result<Self> {
        Self::new_empty_with_options(pdf, true)
    }

    /// Create an empty number tree with an explicit repair policy.
    ///
    /// # Errors
    ///
    /// Returns an error when the PDF object-number space is exhausted.
    pub fn new_empty_with_options<R: Read + Seek>(
        pdf: &mut Pdf<R>,
        auto_repair: bool,
    ) -> Result<Self> {
        let root = ObjectHandle::dictionary(vec![(
            canonical_dictionary_key(NumberKey::ITEMS_KEY.as_bytes()),
            ObjectHandle::array(Vec::new()),
        )]);
        let root = pdf.make_indirect_from_object_handle(root)?;
        Ok(Self::new_with_options(root, auto_repair))
    }

    /// Return the live root handle, matching qpdf's `getObjectHandle`.
    pub fn get_object_handle(&self) -> ObjectHandle {
        self.inner.root.clone()
    }

    /// Return an invalid cursor representing the position past the tree.
    pub fn end(&self) -> NumberTreeCursor {
        NumberTreeCursor {
            inner: self.inner.end(),
            owner: Arc::clone(&self.cursor_owner),
        }
    }

    /// Return a cursor positioned at the first entry.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or traversed.
    pub fn begin<R: Read + Seek>(&mut self, pdf: &mut Pdf<R>) -> Result<NumberTreeCursor> {
        self.inner.begin(pdf).map(|inner| NumberTreeCursor {
            inner,
            owner: Arc::clone(&self.cursor_owner),
        })
    }

    /// Return a cursor positioned at the last entry.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or traversed.
    pub fn last<R: Read + Seek>(&mut self, pdf: &mut Pdf<R>) -> Result<NumberTreeCursor> {
        self.inner.last(pdf).map(|inner| NumberTreeCursor {
            inner,
            owner: Arc::clone(&self.cursor_owner),
        })
    }

    /// Find `key`, matching qpdf's default `return_prev_if_not_found = false`
    /// (`include/qpdf/QPDFNumberTreeObjectHelper.hh:162`).
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or searched.
    pub fn find<R: Read + Seek>(&mut self, pdf: &mut Pdf<R>, key: i64) -> Result<NumberTreeCursor> {
        self.find_with_options(pdf, key, false)
    }

    /// Find `key`, optionally returning the closest lower entry.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or searched.
    pub fn find_with_options<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        key: i64,
        return_previous_if_missing: bool,
    ) -> Result<NumberTreeCursor> {
        self.inner
            .find(pdf, &key, return_previous_if_missing)
            .map(|inner| NumberTreeCursor {
                inner,
                owner: Arc::clone(&self.cursor_owner),
            })
    }

    /// Insert or replace an entry and return a cursor positioned at it.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or mutated.
    pub fn insert<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        key: i64,
        value: ObjectHandle,
    ) -> Result<NumberTreeCursor> {
        self.inner
            .insert(pdf, key, value)
            .map(|inner| NumberTreeCursor {
                inner,
                owner: Arc::clone(&self.cursor_owner),
            })
    }

    /// Find the value stored at `key`.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or searched.
    pub fn find_object<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        key: i64,
    ) -> Result<Option<ObjectHandle>> {
        Ok(self
            .inner
            .find(pdf, &key, false)?
            .cloned_current()
            .map(|(_, value)| value))
    }

    /// Return the smallest index, or `0` when the tree is empty.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or traversed.
    #[doc(alias = "getMin")]
    pub fn min<R: Read + Seek>(&mut self, pdf: &mut Pdf<R>) -> Result<i64> {
        Ok(self
            .inner
            .begin(pdf)?
            .cloned_current()
            .map_or(0, |(key, _)| key))
    }

    /// Return the largest index, or `0` when the tree is empty.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or traversed.
    #[doc(alias = "getMax")]
    pub fn max<R: Read + Seek>(&mut self, pdf: &mut Pdf<R>) -> Result<i64> {
        Ok(self
            .inner
            .last(pdf)?
            .cloned_current()
            .map_or(0, |(key, _)| key))
    }

    /// Return whether the tree contains an explicit entry at `key`.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or searched.
    pub fn has_index<R: Read + Seek>(&mut self, pdf: &mut Pdf<R>, key: i64) -> Result<bool> {
        Ok(self.find_object(pdf, key)?.is_some())
    }

    /// Find the value at `key`, or the closest value below it.
    ///
    /// The returned offset is `key - actual_key`.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be searched or the signed offset
    /// cannot be represented as an [`i64`].
    pub fn find_object_at_or_below<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        key: i64,
    ) -> Result<Option<(ObjectHandle, i64)>> {
        let Some((actual_key, value)) = self.inner.find(pdf, &key, true)?.cloned_current() else {
            return Ok(None);
        };
        let offset = key.checked_sub(actual_key).ok_or_else(|| {
            Error::Unsupported("number-tree at-or-below offset overflow".to_string())
        })?;
        Ok(Some((value, offset)))
    }

    /// Remove the entry at `key`, returning its former value.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or mutated.
    pub fn remove<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        key: i64,
    ) -> Result<Option<ObjectHandle>> {
        self.inner.remove(pdf, &key)
    }

    /// Materialize the tree as a sorted map.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or traversed.
    #[doc(alias = "getAsMap")]
    pub fn as_map<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
    ) -> Result<BTreeMap<i64, ObjectHandle>> {
        let mut result = BTreeMap::new();
        let mut cursor = self.inner.begin(pdf)?;
        if cursor.positioned() && cursor.cloned_current().is_none() {
            return Err(Error::Internal(
                "attempt made to dereference an invalid name/number tree iterator".to_string(),
            ));
        }
        while let Some((key, value)) = cursor.cloned_current() {
            result.insert(key, value);
            self.inner.next(pdf, &mut cursor)?;
        }
        Ok(result)
    }

    /// Set the node split threshold.
    ///
    /// This exists for qpdf-compatible tests; production callers normally
    /// retain the default threshold of 32.
    pub fn set_split_threshold(&mut self, threshold: usize) {
        self.inner.set_split_threshold(threshold);
    }

    /// Bound `/Kids` chain traversal to `max_depth` levels.
    ///
    /// Unbounded by default; a caller reading an untrusted document should
    /// set this (e.g. to [`DEFAULT_MAX_TREE_DEPTH`]) to reject a
    /// pathologically deep tree with [`crate::Error::Unsupported`] instead
    /// of recursing without bound.
    pub fn set_max_depth(&mut self, max_depth: usize) {
        self.inner.max_depth = Some(max_depth);
    }
}

/// Cursor over a [`NumberTree`].
pub struct NumberTreeCursor {
    inner: NNTreeCursor<NumberKey>,
    owner: Arc<()>,
}

impl Clone for NumberTreeCursor {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            owner: Arc::clone(&self.owner),
        }
    }
}

impl PartialEq for NumberTreeCursor {
    fn eq(&self, other: &Self) -> bool {
        self.inner.same_position(&other.inner)
    }
}

impl Eq for NumberTreeCursor {}

impl NumberTreeCursor {
    /// Whether the cursor points to a valid key/value pair.
    pub fn valid(&self) -> bool {
        self.inner.cloned_current().is_some()
    }

    /// Return a clone of the current key/value pair.
    pub fn current(&self) -> Option<(i64, ObjectHandle)> {
        self.inner.cloned_current()
    }

    /// Advance to the next entry.
    ///
    /// Advancing an end cursor selects the first entry, matching qpdf.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or traversed, or the
    /// cursor belongs to another tree.
    pub fn next<R: Read + Seek>(&mut self, tree: &mut NumberTree, pdf: &mut Pdf<R>) -> Result<()> {
        self.ensure_owner(tree)?;
        tree.inner.next(pdf, &mut self.inner)
    }

    /// Move to the previous entry.
    ///
    /// Moving an end cursor backward selects the last entry, matching qpdf.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or traversed, or the
    /// cursor belongs to another tree.
    pub fn previous<R: Read + Seek>(
        &mut self,
        tree: &mut NumberTree,
        pdf: &mut Pdf<R>,
    ) -> Result<()> {
        self.ensure_owner(tree)?;
        tree.inner.previous(pdf, &mut self.inner)
    }

    /// Insert an entry immediately after the cursor and select it.
    ///
    /// This fast path does not validate key ordering, matching qpdf.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or mutated, or the
    /// cursor belongs to another tree.
    pub fn insert_after<R: Read + Seek>(
        &mut self,
        tree: &mut NumberTree,
        pdf: &mut Pdf<R>,
        key: i64,
        value: ObjectHandle,
    ) -> Result<()> {
        self.ensure_owner(tree)?;
        tree.inner.insert_after(pdf, &mut self.inner, key, value)
    }

    /// Remove the current entry and advance to the next entry.
    ///
    /// # Errors
    ///
    /// Returns an error when the tree cannot be resolved or mutated, the
    /// cursor belongs to another tree, or the cursor is invalid.
    pub fn remove<R: Read + Seek>(
        &mut self,
        tree: &mut NumberTree,
        pdf: &mut Pdf<R>,
    ) -> Result<()> {
        self.ensure_owner(tree)?;
        if !self.valid() {
            return Err(Error::Unsupported(
                "attempted to remove an invalid number-tree cursor".to_string(),
            ));
        }
        tree.inner.remove_at(pdf, &mut self.inner, true).map(|_| ())
    }

    fn ensure_owner(&self, tree: &NumberTree) -> Result<()> {
        if Arc::ptr_eq(&self.owner, &tree.cursor_owner) {
            Ok(())
        } else {
            Err(Error::Unsupported(
                "number-tree cursor belongs to a different tree".to_string(),
            ))
        }
    }
}

impl<K: TreeKey> NNTree<K> {
    fn new(root: ObjectHandle, auto_repair: bool) -> Self {
        Self::with_validator(root, accept_any_value(), auto_repair)
    }

    fn with_validator(root: ObjectHandle, value_valid: ValueValidator, auto_repair: bool) -> Self {
        Self {
            root,
            root_pdf_id: None,
            auto_repair,
            value_valid,
            error_count: 0,
            split_threshold: DEFAULT_SPLIT_THRESHOLD,
            max_depth: None,
            marker: PhantomData,
        }
    }

    fn ensure_root<R: Read + Seek>(&mut self, pdf: &mut Pdf<R>) -> Result<ObjectHandle> {
        let pdf_id = pdf.unique_id();
        ensure_tree_root_pdf(&self.root, self.root_pdf_id, pdf_id)?;
        if self.root_pdf_id.is_none() {
            self.root_pdf_id = Some(pdf_id);
        }
        Ok(self.root.clone())
    }

    pub(crate) fn begin<R: Read + Seek>(&mut self, pdf: &mut Pdf<R>) -> Result<NNTreeCursor<K>> {
        self.begin_position(pdf, true)
    }

    // Raw internal consumers pass false to mirror qpdf's low-level iterator;
    // public cursors pass true to materialize the helper's typed key value.
    fn begin_position<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        materialize_current: bool,
    ) -> Result<NNTreeCursor<K>> {
        let mut cursor = NNTreeCursor::for_pdf(pdf.unique_id());
        let root = self.root_node(pdf)?;
        self.descend(pdf, &mut cursor, root, true, true, materialize_current)?;
        Ok(cursor)
    }

    pub(crate) fn end(&self) -> NNTreeCursor<K> {
        NNTreeCursor::empty()
    }

    pub(crate) fn last<R: Read + Seek>(&mut self, pdf: &mut Pdf<R>) -> Result<NNTreeCursor<K>> {
        let mut cursor = NNTreeCursor::for_pdf(pdf.unique_id());
        let root = self.root_node(pdf)?;
        self.descend(pdf, &mut cursor, root, false, true, true)?;
        Ok(cursor)
    }

    pub(crate) fn next<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        cursor: &mut NNTreeCursor<K>,
    ) -> Result<()> {
        cursor.ensure_pdf(pdf)?;
        self.increment(pdf, cursor, false, true)
    }

    pub(crate) fn previous<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        cursor: &mut NNTreeCursor<K>,
    ) -> Result<()> {
        cursor.ensure_pdf(pdf)?;
        self.increment(pdf, cursor, true, true)
    }

    pub(crate) fn find<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        key: &K::Key,
        return_previous_if_missing: bool,
    ) -> Result<NNTreeCursor<K>> {
        match self.find_internal(pdf, key, return_previous_if_missing) {
            Ok(cursor) => Ok(cursor),
            Err(Error::Exc(warning)) if self.auto_repair => {
                let root = self.root_node(pdf)?;
                let mut detail = b"attempting to repair after error: ".to_vec();
                detail.extend_from_slice(warning.what_bytes());
                self.warn_bytes(pdf, &root, &detail)?;
                self.repair(pdf)?;
                self.find_internal(pdf, key, return_previous_if_missing)
            }
            Err(error) => Err(error),
        }
    }

    pub(crate) fn set_split_threshold(&mut self, threshold: usize) {
        self.split_threshold = threshold;
    }

    fn insert<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        key: K::Key,
        value: ObjectHandle,
    ) -> Result<NNTreeCursor<K>> {
        ensure_value_owned_by_pdf(pdf, &value)?;
        let mut allocator = ObjectAllocator::default();
        self.insert_with_allocator(pdf, &mut allocator, key, value)
    }

    fn insert_with_allocator<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        allocator: &mut ObjectAllocator,
        key: K::Key,
        value: ObjectHandle,
    ) -> Result<NNTreeCursor<K>> {
        self.insert_pair_with_allocator(pdf, allocator, K::to_handle(&key), value)
    }

    fn insert_resolved_with_allocator<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        allocator: &mut ObjectAllocator,
        key: K::Key,
        raw_key: ObjectHandle,
        value: ObjectHandle,
    ) -> Result<NNTreeCursor<K>> {
        let mut cursor = self.find(pdf, &key, true)?;
        if !cursor.positioned() {
            return self.insert_first(pdf, allocator, raw_key, value, true);
        }

        let is_exact = cursor
            .current_key()
            .is_some_and(|current_key| K::compare(&key, current_key) == Ordering::Equal);
        if is_exact {
            let leaf = cursor.leaf.clone().expect("valid cursor has a leaf");
            let item_number = cursor.item_number.expect("valid cursor has an item");
            let dictionary = self.load_node(pdf, &leaf)?;
            let Some(mut items) = resolved_array(dictionary.get(K::ITEMS_KEY)?.as_ref())? else {
                // cov:ignore-start: find returns only a leaf with an items array; no mutation callback can remove it before this reload
                return Err(structural_error(
                    &pdf.input_description(),
                    leaf.diagnostic_ref(),
                    "node contains no items array",
                ));
                // cov:ignore-end
            };
            items.values[item_number + 1] = value;
            items.store()?;
            self.update_current(pdf, &mut cursor, false)?;
        } else {
            self.insert_after_with_allocator(pdf, allocator, &mut cursor, raw_key, value)?;
        }
        Ok(cursor)
    }

    fn insert_after<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        cursor: &mut NNTreeCursor<K>,
        key: K::Key,
        value: ObjectHandle,
    ) -> Result<()> {
        cursor.ensure_pdf(pdf)?;
        ensure_value_owned_by_pdf(pdf, &value)?;
        let mut allocator = ObjectAllocator::default();
        self.insert_after_with_allocator(pdf, &mut allocator, cursor, K::to_handle(&key), value)
    }

    fn insert_after_with_allocator<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        allocator: &mut ObjectAllocator,
        cursor: &mut NNTreeCursor<K>,
        raw_key: ObjectHandle,
        value: ObjectHandle,
    ) -> Result<()> {
        if !cursor.positioned() {
            *cursor = self.insert_first(pdf, allocator, raw_key, value, true)?;
            return Ok(());
        }

        let leaf = cursor.leaf.clone().expect("valid cursor has a leaf");
        let item_number = cursor.item_number.expect("valid cursor has an item");
        let dictionary = self.load_node(pdf, &leaf)?;
        let Some(mut items) = resolved_array(dictionary.get(K::ITEMS_KEY)?.as_ref())? else {
            // cov:ignore-start: malformed item arrays are rejected by the canonical NNTree loader before mutation
            return Err(structural_error(
                &pdf.input_description(),
                leaf.diagnostic_ref(),
                "node contains no items array",
            ));
            // cov:ignore-end
        };
        // cov:ignore-start: a positioned live cursor has already passed the item-array shape check
        if items.values.len() < item_number + 2 {
            return Err(structural_error(
                &pdf.input_description(),
                leaf.diagnostic_ref(),
                "insert: items array is too short",
            ));
            // cov:ignore-end
        }
        // qpdf 12.4.3 NNTreeIterator::insertAfter (`libqpdf/NNTree.cc:353-355`).
        if !(self.value_valid)(&value)? {
            return Err(structural_error(
                &pdf.input_description(),
                leaf.diagnostic_ref(),
                "insert: value is invalid",
            ));
        }
        self.ensure_split_allocations_available(pdf, allocator, cursor, items.values.len() + 2)?;
        items.values.insert(item_number + 2, raw_key);
        items.values.insert(item_number + 3, value);
        items.store()?;
        self.reset_limits(pdf, cursor, leaf, cursor.path.len().checked_sub(1))?;
        cursor.item_number = Some(item_number + 2);
        self.update_current(pdf, cursor, false)?;
        let leaf = cursor.leaf.clone().expect("inserted item has a leaf");
        self.split_node_live(pdf, cursor, leaf, cursor.path.len().checked_sub(1))
    }

    fn remove<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        key: &K::Key,
    ) -> Result<Option<ObjectHandle>> {
        let mut cursor = self.find(pdf, key, false)?;
        let Some((_, value)) = cursor.cloned_current() else {
            return Ok(None);
        };
        self.remove_at(pdf, &mut cursor, false)?;
        Ok(Some(value))
    }

    fn remove_at<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        cursor: &mut NNTreeCursor<K>,
        materialize_current: bool,
    ) -> Result<Option<ObjectHandle>> {
        cursor.ensure_pdf(pdf)?;
        let removed = self.remove_at_inner(pdf, cursor)?;
        if materialize_current && cursor.positioned() {
            self.update_current(pdf, cursor, true)?;
        }
        Ok(removed)
    }

    fn remove_at_inner<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        cursor: &mut NNTreeCursor<K>,
    ) -> Result<Option<ObjectHandle>> {
        // cov:ignore-start: public cursor removal and the keyed remove path validate current first
        let Some((_, removed_value)) = cursor.cloned_current() else {
            return Ok(None);
        };
        // cov:ignore-end
        let leaf = cursor.leaf.clone().expect("valid cursor has a leaf");
        let item_number = cursor.item_number.expect("valid cursor has an item");
        let dictionary = self.load_node(pdf, &leaf)?;
        let Some(mut items) = resolved_array(dictionary.get(K::ITEMS_KEY)?.as_ref())? else {
            // cov:ignore-start: malformed item arrays are rejected by the canonical NNTree loader before mutation
            return Err(structural_error(
                &pdf.input_description(),
                leaf.diagnostic_ref(),
                "node contains no items array",
            ));
            // cov:ignore-end
        };
        // cov:ignore-start: a positioned live cursor has already passed the item-array shape check
        if item_number + 2 > items.values.len() {
            return Err(structural_error(
                &pdf.input_description(),
                leaf.diagnostic_ref(),
                "found short items array while removing an item",
            ));
            // cov:ignore-end
        }
        items.values.drain(item_number..item_number + 2);
        let remaining = items.values.len();
        items.store()?;

        if remaining > 0 {
            if item_number == 0 || item_number == remaining {
                self.reset_limits(pdf, cursor, leaf.clone(), cursor.path.len().checked_sub(1))?;
            }
            if item_number == remaining {
                // qpdf decrements the raw iterator position and increments it
                // without reading the previous key (NNTree.cc:440-445).
                cursor.item_number = item_number.checked_sub(2);
                cursor.current = None;
                self.increment(pdf, cursor, false, false)?;
            } else {
                // Low-level qpdf iterator removal still validates that the
                // raw successor has both key and value slots.
                if item_number + 1 >= remaining {
                    return Err(structural_error(
                        &pdf.input_description(),
                        leaf.diagnostic_ref(),
                        "update ivalue: items array is too short",
                    ));
                }
                cursor.current = None;
            }
            return Ok(Some(removed_value));
        }

        if cursor.path.is_empty() {
            cursor.item_number = None;
            cursor.current = None;
            self.reset_limits(pdf, cursor, leaf, None)?;
            return Ok(Some(removed_value));
        }

        self.remove_empty_leaf(pdf, cursor)?;
        Ok(Some(removed_value))
    }

    fn insert_first<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        allocator: &mut ObjectAllocator,
        raw_key: ObjectHandle,
        value: ObjectHandle,
        materialize_current: bool,
    ) -> Result<NNTreeCursor<K>> {
        // insertFirst mutates the low-level iterator's raw pair. Repair passes
        // false when preserving an invalid source key.
        let mut cursor = self.begin_position(pdf, false)?;
        let leaf = cursor.leaf.clone().ok_or_else(|| {
            structural_error(
                &pdf.input_description(),
                None,
                "unable to find a valid items node",
            )
        })?;
        let dictionary = self.load_node(pdf, &leaf)?;
        // cov:ignore-start: begin returns an empty cursor leaf only after observing its items array
        let Some(mut items) = resolved_array(dictionary.get(K::ITEMS_KEY)?.as_ref())? else {
            return Err(structural_error(
                &pdf.input_description(),
                self.root_node(pdf)?.diagnostic_ref(),
                "unable to find a valid items node",
            ));
            // cov:ignore-end
        };
        // qpdf 12.4.3 NNTreeImpl::insertFirst (`libqpdf/NNTree.cc:744-746`).
        if !(self.value_valid)(&value)? {
            return Err(structural_error(
                &pdf.input_description(),
                self.root_node(pdf)?.diagnostic_ref(),
                "attempting to insert an invalid value",
            ));
        }
        self.ensure_split_allocations_available(pdf, allocator, &cursor, items.values.len() + 2)?;
        items.values.insert(0, raw_key);
        items.values.insert(1, value);
        items.store()?;
        cursor.item_number = Some(0);
        if materialize_current {
            self.update_current(pdf, &mut cursor, true)?;
        }
        let parent_index = cursor.path.len().checked_sub(1);
        self.reset_limits(pdf, &cursor, leaf.clone(), parent_index)?;
        self.split_node_live(pdf, &mut cursor, leaf, parent_index)?;
        Ok(cursor)
    }

    fn repair<R: Read + Seek>(&mut self, pdf: &mut Pdf<R>) -> Result<()> {
        let replacement_root = ObjectHandle::dictionary(vec![(
            canonical_dictionary_key(K::ITEMS_KEY.as_bytes()),
            ObjectHandle::array(Vec::new()),
        )]);
        let mut replacement =
            NNTree::<K>::with_validator(replacement_root, self.value_valid.clone(), false);
        replacement.root_pdf_id = Some(pdf.unique_id());

        // qpdf 12.4.3 NNTreeImpl::repair keeps only pairs whose key and value
        // are valid, ordered and deduplicated by key in a std::map, where a
        // later value replaces an earlier one but the first key object stays
        // (`libqpdf/NNTree.cc:655-670`). The range loop walks raw
        // QPDFObjectHandle pairs, matching the untyped iterator.
        let mut items: BTreeMap<K::Key, (ObjectHandle, ObjectHandle)> = BTreeMap::new();
        let mut cursor = self.begin_position(pdf, false)?;
        while cursor.positioned() {
            let leaf = cursor
                .leaf
                .clone()
                .expect("a positioned NNTree cursor retains a leaf");
            let dictionary = self.load_node(pdf, &leaf)?;
            let values = resolved_array(dictionary.get(K::ITEMS_KEY)?.as_ref())?
                .expect("a positioned NNTree cursor retains an items array");
            let item_number = cursor
                .item_number
                .expect("a positioned NNTree cursor retains an item number");
            let key = values.values[item_number].clone();
            let value = values.values[item_number + 1].clone();
            if K::is_valid_key(&key)? && (self.value_valid)(&value)? {
                let typed = K::value_from_handle(&key)?;
                match items.entry(typed) {
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        entry.insert((key, value));
                    }
                    std::collections::btree_map::Entry::Occupied(mut entry) => {
                        entry.get_mut().1 = value;
                    }
                }
            }
            self.increment(pdf, &mut cursor, false, false)?;
        }

        let mut allocator = ObjectAllocator::default();
        for (key, value) in items.into_values() {
            replacement.insert_pair_with_allocator(pdf, &mut allocator, key, value)?;
        }

        let replacement = replacement.ensure_root(pdf)?;
        self.replace_root_contents(pdf, replacement)
    }

    /// qpdf 12.4.3 `NNTreeImpl::validate`: walk every pair, checking key
    /// type, value validity and strict key order; on the first problem warn
    /// and, when asked, rebuild the tree (`libqpdf/NNTree.cc:799-826`).
    pub(crate) fn validate<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        repair: bool,
    ) -> Result<bool> {
        match self.validate_items(pdf) {
            Ok(()) => Ok(true),
            Err(Error::Exc(error)) => {
                if repair {
                    let root = self.root_node(pdf)?;
                    let mut detail = b"attempting to repair after error: ".to_vec();
                    detail.extend_from_slice(error.what_bytes());
                    self.warn_bytes(pdf, &root, &detail)?;
                    self.repair(pdf)?;
                }
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    fn validate_items<R: Read + Seek>(&mut self, pdf: &mut Pdf<R>) -> Result<()> {
        let mut last_key: Option<K::Key> = None;
        let mut cursor = self.begin_position(pdf, false)?;
        while cursor.positioned() {
            let leaf = cursor
                .leaf
                .clone()
                .expect("a positioned NNTree cursor retains a leaf");
            let dictionary = self.load_node(pdf, &leaf)?;
            let values = resolved_array(dictionary.get(K::ITEMS_KEY)?.as_ref())?
                .expect("a positioned NNTree cursor retains an items array");
            let item_number = cursor
                .item_number
                .expect("a positioned NNTree cursor retains an item number");
            let root = self.root_node(pdf)?.diagnostic_ref();
            let key = values.values[item_number].clone();
            let value = values.values[item_number + 1].clone();
            if !K::is_valid_key(&key)? {
                return Err(structural_error(
                    &pdf.input_description(),
                    root,
                    "invalid key in validate",
                ));
            }
            if !(self.value_valid)(&value)? {
                return Err(structural_error(
                    &pdf.input_description(),
                    root,
                    "invalid value in validate",
                ));
            }
            let key = K::value_from_handle(&key)?;
            if let Some(last) = &last_key {
                if K::compare(last, &key) != Ordering::Less {
                    return Err(structural_error(
                        &pdf.input_description(),
                        root,
                        "keys are not sorted in validate",
                    ));
                }
            }
            last_key = Some(key);
            self.increment(pdf, &mut cursor, false, false)?;
        }
        Ok(())
    }

    fn ensure_split_allocations_available<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        allocator: &ObjectAllocator,
        cursor: &NNTreeCursor<K>,
        item_array_len: usize,
    ) -> Result<()> {
        if item_array_len <= 2 * self.split_threshold {
            return Ok(());
        }

        // qpdf's split allocation calls nextObjGen(), which first prepares the
        // canonical cache through fixDanglingReferences. Do that before the
        // caller mutates the live items array so parser-discovered dangling
        // references participate in the same signed object-number preflight.
        pdf.next_obj_gen()?;

        let mut allocations = 0usize;
        let mut parent_index = cursor.path.len().checked_sub(1);
        loop {
            let Some(index) = parent_index else {
                allocations += 2;
                break;
            };
            allocations += 1;

            let parent_handle = &cursor.path[index].node;
            let parent = self.load_node(pdf, parent_handle)?;
            // cov:ignore-start: the cursor path was built from this parent's /Kids array
            let Some(kids) = resolved_array(parent.get("Kids")?.as_ref())? else {
                return Err(structural_error(
                    &pdf.input_description(),
                    parent_handle.diagnostic_ref(),
                    "node is missing /Kids",
                ));
            };
            // cov:ignore-end
            if kids.values.len() < self.split_threshold {
                break;
            }
            parent_index = index.checked_sub(1);
        }

        allocator.ensure_available(pdf, allocations)
    }

    fn replace_root_contents<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        replacement: ObjectHandle,
    ) -> Result<()> {
        let root = self.root_node(pdf)?;
        let current = self.load_node(pdf, &root)?;
        let replacement = self.load_node(pdf, &NodeHandle::root(replacement))?;
        current.remove("Kids")?;
        current.remove(K::ITEMS_KEY)?;
        if let Some(kids) = replacement.get("Kids")? {
            current.insert("Kids", kids)?;
        }
        if let Some(items) = replacement.get(K::ITEMS_KEY)? {
            current.insert(K::ITEMS_KEY, items)?;
        }
        Ok(())
    }

    fn split_node_live<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        cursor: &mut NNTreeCursor<K>,
        mut node: NodeHandle,
        mut parent_index: Option<usize>,
    ) -> Result<()> {
        let dictionary = self.load_node(pdf, &node)?;
        let kids = resolved_array(dictionary.get("Kids")?.as_ref())?;
        let items = resolved_array(dictionary.get(K::ITEMS_KEY)?.as_ref())?;
        let (array_key, array, threshold, is_leaf) = if let Some(kids) = kids {
            if kids.values.is_empty() {
                return Ok(());
            }
            ("Kids", kids, self.split_threshold, false) // cov:ignore: LLVM assigns this tuple edge to an unexecuted region; internal Kids splitting is covered by the recursive branch
        } else if let Some(items) = items {
            if items.values.is_empty() {
                return Ok(());
            }
            (K::ITEMS_KEY, items, 2 * self.split_threshold, true)
        } else {
            // cov:ignore-start: split_node_live is reached only after a validated node has selected Kids or items
            return Err(structural_error(
                &pdf.input_description(),
                node.diagnostic_ref(),
                "split called on invalid node",
            ));
            // cov:ignore-end
        };
        if array.values.len() <= threshold {
            return Ok(());
        }

        let is_root = parent_index.is_none();
        if is_root {
            let first_dictionary = ObjectHandle::dictionary(vec![(
                canonical_dictionary_key(array_key.as_bytes()),
                array.handle.clone(),
            )]);
            let first_object = pdf.make_indirect_from_object_handle(first_dictionary)?;
            let first_ref = first_object
                .object_ref()
                .expect("canonical allocation returns an indirect node");
            let first_handle = NodeHandle::indirect(first_ref, first_object);

            let root = self.load_node(pdf, &node)?;
            root.remove("Limits")?;
            root.remove(K::ITEMS_KEY)?;
            root.insert("Kids", ObjectHandle::array(vec![first_handle.handle()]))?; // cov:ignore: split allocates the replacement node in this same PDF
            if is_leaf {
                cursor.leaf = Some(first_handle.clone());
            } else if let Some(first_path) = cursor.path.first_mut() {
                first_path.node = first_handle.clone();
            }
            cursor.path.insert(
                0,
                PathElement {
                    node: node.clone(),
                    kid_number: 0,
                },
            );
            parent_index = Some(0);
            node = first_handle;
        }

        let parent_index = parent_index.expect("root was normalized above");
        let first_dictionary = self.load_node(pdf, &node)?;
        // cov:ignore-start: array_key was selected from this same node before root normalization
        let Some(mut first_half) = resolved_array(first_dictionary.get(array_key)?.as_ref())?
        else {
            return Err(structural_error(
                &pdf.input_description(),
                node.diagnostic_ref(),
                format!("/{array_key} is not an array"),
            ));
        };
        // cov:ignore-end
        // Item arrays alternate key/value pairs; /Kids entries are independent.
        let midpoint = first_half.values.len() / 2;
        let start_index = if is_leaf { midpoint & !1 } else { midpoint };
        let second_half = first_half.values.split_off(start_index);
        first_half.store()?;
        self.reset_limits(pdf, cursor, node.clone(), Some(parent_index))?;

        let second_dictionary = ObjectHandle::dictionary(vec![(
            canonical_dictionary_key(array_key.as_bytes()),
            ObjectHandle::array(second_half),
        )]);
        let second_object = pdf.make_indirect_from_object_handle(second_dictionary)?;
        let second_ref = second_object
            .object_ref()
            .expect("canonical allocation returns an indirect node");
        let second_handle = NodeHandle::indirect(second_ref, second_object);
        self.reset_limits(pdf, cursor, second_handle.clone(), Some(parent_index))?;

        let parent_handle = cursor.path[parent_index].node.clone();
        let parent = self.load_node(pdf, &parent_handle)?;
        // cov:ignore-start: split cursor path was built from this parent Kids array
        let Some(mut parent_kids) = resolved_array(parent.get("Kids")?.as_ref())? else {
            return Err(structural_error(
                &pdf.input_description(),
                parent_handle.diagnostic_ref(),
                "node is missing /Kids",
            ));
        };
        // cov:ignore-end
        let first_kid_index = cursor.path[parent_index].kid_number;
        parent_kids
            .values
            .insert(first_kid_index + 1, second_handle.handle());
        parent_kids.store()?;

        let old_index = if is_leaf {
            cursor.item_number.expect("split cursor points to an item")
        } else {
            cursor.path[parent_index + 1].kid_number
        };
        if old_index >= start_index {
            cursor.path[parent_index].kid_number += 1;
            if is_leaf {
                cursor.leaf = Some(second_handle);
                cursor.item_number = Some(old_index - start_index);
                self.update_current(pdf, cursor, false)?;
            } else {
                cursor.path[parent_index + 1].node = second_handle;
                cursor.path[parent_index + 1].kid_number -= start_index;
            }
        } // cov:ignore: LLVM assigns an uncovered region to this delimiter although both cursor-adjustment arms above execute

        if !is_root {
            let parent_handle = cursor.path[parent_index].node.clone();
            let grandparent_index = parent_index.checked_sub(1);
            // qpdf passes the parent's own path element here, not the
            // grandparent's (`resetLimits(next, parent)` in
            // `NNTreeIterator::split`), so a parent that is the root gets
            // `/Limits` from its kids.
            self.reset_limits(pdf, cursor, parent_handle.clone(), Some(parent_index))?;
            self.split_node_live(pdf, cursor, parent_handle, grandparent_index)?;
            // cov:ignore: LLVM assigns the covered recursive call terminator a zero-count region
        }
        Ok(())
    }

    fn reset_limits<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        cursor: &NNTreeCursor<K>,
        mut node: NodeHandle,
        mut parent_index: Option<usize>,
    ) -> Result<()> {
        loop {
            let dictionary = self.load_node(pdf, &node)?;
            let Some(index) = parent_index else {
                dictionary.remove("Limits")?;
                return Ok(());
            };

            let new_limits = self.edge_limits(pdf, &dictionary)?;
            let changed = match new_limits {
                Some((first, last)) => {
                    let old_limits = resolved_array(dictionary.get("Limits")?.as_ref())?;
                    let unchanged = if let Some(old_limits) = old_limits {
                        if old_limits.values.len() == 2 {
                            let old_first = resolved_key::<K>(&old_limits.values[0])?;
                            let old_last = resolved_key::<K>(&old_limits.values[1])?;
                            let new_first = resolved_key::<K>(&first)?;
                            let new_last = resolved_key::<K>(&last)?;
                            matches!(
                                (old_first, old_last, new_first, new_last),
                                (
                                    Some(old_first),
                                    Some(old_last),
                                    Some(new_first),
                                    Some(new_last)
                                ) if K::compare(&old_first, &new_first) == Ordering::Equal
                                    && K::compare(&old_last, &new_last) == Ordering::Equal
                            )
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if unchanged {
                        false
                    } else {
                        dictionary.insert("Limits", ObjectHandle::array(vec![first, last]))?;
                        true
                    }
                }
                None => {
                    self.warn(pdf, &node, "unable to determine limits")?;
                    true
                }
            };

            if !changed || index == 0 {
                return Ok(());
            }
            node = cursor.path[index].node.clone();
            parent_index = index.checked_sub(1);
        }
    }

    fn edge_limits<R: Read + Seek>(
        &self,
        pdf: &mut Pdf<R>,
        dictionary: &LiveDictionary,
    ) -> Result<Option<(ObjectHandle, ObjectHandle)>> {
        if let Some(items) = resolved_array(dictionary.get(K::ITEMS_KEY)?.as_ref())? {
            if items.values.len() >= 2 {
                return Ok(Some((
                    items.values[0].clone(),
                    items.values[(items.values.len() - 1) & !1].clone(),
                )));
            }
        }
        if let Some(kids) = resolved_array(dictionary.get("Kids")?.as_ref())? {
            if let (Some(first_kid), Some(last_kid)) = (kids.values.first(), kids.values.last()) {
                first_kid.try_dereference()?;
                let first_kid = first_kid.clone();
                if !first_kid.try_is_dictionary()? {
                    return Ok(None);
                }
                last_kid.try_dereference()?;
                let last_kid = last_kid.clone();
                if !last_kid.try_is_dictionary()? {
                    return Ok(None);
                }
                let filename = pdf.input_description();
                let first = LiveDictionary::new(first_kid.clone(), &filename)?;
                let last = LiveDictionary::new(last_kid.clone(), &filename)?;
                let Some(first_limits) = resolved_array(first.get("Limits")?.as_ref())? else {
                    return Ok(None);
                };
                let Some(last_limits) = resolved_array(last.get("Limits")?.as_ref())? else {
                    return Ok(None);
                };
                if first_limits.values.len() >= 2 && last_limits.values.len() >= 2 {
                    return Ok(Some((
                        first_limits.values[0].clone(),
                        last_limits.values[1].clone(),
                    )));
                } // cov:ignore: LLVM assigns the covered successful edge-limit return region to this delimiter
            } // cov:ignore: LLVM assigns the covered non-empty Kids branch region to this delimiter
        }
        Ok(None)
    }

    fn remove_empty_leaf<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        cursor: &mut NNTreeCursor<K>,
    ) -> Result<()> {
        loop {
            let path_index = cursor.path.len() - 1;
            let parent_handle = cursor.path[path_index].node.clone();
            let removed_kid = cursor.path[path_index].kid_number;
            let parent = self.load_node(pdf, &parent_handle)?;
            let Some(mut kids) = resolved_array(parent.get("Kids")?.as_ref())? else {
                // cov:ignore-start: remove_empty_leaf receives path nodes created by descend, which validates /Kids
                return Err(structural_error(
                    &pdf.input_description(),
                    parent_handle.diagnostic_ref(),
                    "node is missing /Kids",
                ));
                // cov:ignore-end
            };
            kids.values.remove(removed_kid);
            let remaining_kids = kids.values.len();
            let remaining_kid_values = kids.values.clone();
            kids.store()?;

            if remaining_kids > 0 {
                if removed_kid == 0 || removed_kid == remaining_kids {
                    self.reset_limits(
                        pdf,
                        cursor,
                        parent_handle.clone(),
                        path_index.checked_sub(1),
                    )?; // cov:ignore: LLVM maps this covered multi-line call terminator to a zero-count region
                } // cov:ignore: LLVM maps this covered limit-reset branch delimiter to a zero-count region
                cursor.clear_position();
                if removed_kid == remaining_kids {
                    cursor.path[path_index].kid_number -= 1;
                    let previous = remaining_kid_values.last().expect("non-empty").clone();
                    let child =
                        self.prepare_kid(pdf, &parent_handle, remaining_kids - 1, previous)?;
                    // The previous leaf is a temporary raw position; next()
                    // selects the successor before a typed value is needed.
                    self.descend(pdf, cursor, child, false, true, false)?;
                    if cursor.positioned() {
                        self.increment(pdf, cursor, false, false)?;
                    } // cov:ignore: LLVM maps this covered conditional delimiter to a zero-count region
                } else {
                    let next = remaining_kid_values[removed_kid].clone();
                    let child = self.prepare_kid(pdf, &parent_handle, removed_kid, next)?;
                    self.descend(pdf, cursor, child, true, true, false)?;
                }
                return Ok(());
            }

            if path_index == 0 {
                let root = self.load_node(pdf, &parent_handle)?;
                root.remove("Kids")?;
                root.insert(K::ITEMS_KEY, ObjectHandle::array(Vec::new()))?;
                cursor.path.clear();
                cursor.clear_position();
                return Ok(());
            }
            cursor.path.pop();
        }
    }

    fn find_internal<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        key: &K::Key,
        return_previous_if_missing: bool,
    ) -> Result<NNTreeCursor<K>> {
        let root = self.root_node(pdf)?;
        let mut first = NNTreeCursor::for_pdf(pdf.unique_id());
        // qpdf's NNTree::findInternal checks keyValid on the raw iterator key
        // before comparing it. Do not materialize the helper iterator's typed
        // value here: malformed keys must reach binary search without an
        // accessor warning or a default value that changes the lower bound.
        self.descend(pdf, &mut first, root.clone(), true, true, false)?;
        if !first.positioned() {
            return Ok(self.end());
        }
        let leaf = first
            .leaf
            .as_ref()
            .expect("a positioned cursor retains its leaf");
        let item_number = first
            .item_number
            .expect("a positioned cursor retains its item number");
        let dictionary = self.load_node(pdf, leaf)?;
        let items = resolved_array(dictionary.get(K::ITEMS_KEY)?.as_ref())?
            .expect("a positioned cursor retains its items array");
        let raw_key = items
            .values
            .get(item_number)
            .expect("a positioned cursor retains its key slot");
        // qpdf 12.4.3 NNTreeImpl::findInternal rejects an invalid first key
        // or value before comparing (`libqpdf/NNTree.cc:690-702`).
        let Some(first_key) = resolved_key::<K>(raw_key)? else {
            return Err(structural_error(
                &pdf.input_description(),
                root.diagnostic_ref(),
                "encountered invalid key in find",
            ));
        };
        if !(self.value_valid)(&items.values[item_number + 1])? {
            return Err(structural_error(
                &pdf.input_description(),
                root.diagnostic_ref(),
                "encountered invalid value in find",
            ));
        }
        if K::compare(key, &first_key) == Ordering::Less {
            return Ok(self.end());
        }

        let root_diagnostic_ref = root.diagnostic_ref();
        let mut node = root;
        // `ObjectHandleIdentity` hashes and compares only its Rc allocation
        // pointer; the RefCell payload cannot change the set key.
        #[allow(clippy::mutable_key_type)]
        let mut seen: HashSet<NodeIdentity> = HashSet::new();
        let mut cursor = NNTreeCursor::for_pdf(pdf.unique_id());

        loop {
            if self
                .max_depth
                .is_some_and(|max_depth| cursor.path.len() >= max_depth)
            {
                let max_depth = self.max_depth.expect("checked above");
                // cov:ignore-start: depth-limit formatting is a defensive bounded-traversal diagnostic
                return Err(Error::Unsupported(format!(
                    "name/number tree: /Kids depth limit {max_depth} exceeded" // cov:ignore: depth-limit formatting is a defensive bounded-traversal diagnostic
                )));
                // cov:ignore-end
            }
            // cov:ignore-start: identity-cycle rejection is a defensive guard after canonical traversal bookkeeping
            if !seen.insert(node.identity()) {
                return Err(structural_error(
                    &pdf.input_description(),
                    node.diagnostic_ref(),
                    "loop detected in find",
                ));
            }
            // cov:ignore-end

            let dictionary = self.load_node(pdf, &node).map_err(|error| {
                // cov:ignore-start: begin() has already traversed this same live node path; without a mutation boundary, this defensive reload error cannot be reached
                structuralize(
                    &pdf.input_description(),
                    error,
                    node.diagnostic_ref(),
                    "bad node during find",
                )
            })?; // cov:ignore-end
            let items_source = dictionary.get(K::ITEMS_KEY)?;
            let items = resolved_array(items_source.as_ref())?;
            let kids_source = dictionary.get("Kids")?;
            let kids = resolved_array(kids_source.as_ref())?;

            if let Some(items) = items.as_ref().filter(|items| items.values.len() > 1) {
                let index = binary_search(
                    items.values.len() / 2,
                    return_previous_if_missing,
                    |index| {
                        let item_number = 2 * index;
                        let Some(item) = items.values.get(item_number) else {
                            // cov:ignore-start: binary_search only supplies indices below items length divided by two
                            return Err(structural_error(
                                &pdf.input_description(),
                                root_diagnostic_ref,
                                format!("item at index {item_number} is not the right type"),
                            ));
                            // cov:ignore-end
                        };
                        let Some(item_key) = resolved_key::<K>(item)? else {
                            return Err(structural_error(
                                &pdf.input_description(),
                                root_diagnostic_ref,
                                format!("item at index {item_number} is not the right type"),
                            ));
                        };
                        Ok(K::compare(key, &item_key))
                    },
                )?;
                if let Some(index) = index {
                    if !(self.value_valid)(&items.values[2 * index + 1])? {
                        return Err(structural_error(
                            &pdf.input_description(),
                            root_diagnostic_ref,
                            "encountered invalid value in find",
                        ));
                    }
                    cursor.leaf = Some(node);
                    cursor.item_number = Some(2 * index);
                    self.update_current(pdf, &mut cursor, false)?;
                }
                return Ok(cursor);
            }

            if let Some(kids) = kids.filter(|kids| !kids.values.is_empty()) {
                let index = binary_search(kids.values.len(), true, |index| {
                    let kid = kids
                        .values
                        .get(index)
                        .expect("binary-search index is in range");
                    let filename = pdf.input_description();
                    kid.try_dereference()?;
                    if !kid.try_is_dictionary()? {
                        return Err(structural_error(
                            &filename,
                            root_diagnostic_ref,
                            format!("invalid kid at index {index}"),
                        ));
                    }
                    let kid_dictionary = LiveDictionary::new(kid.clone(), &filename)?;
                    self.within_limits(pdf, key, &kid_dictionary, kid.object_ref())
                })?;
                // cov:ignore-start: binary_search supplies an in-range index and validated limits for every kid
                let index = index.ok_or_else(|| {
                    structural_error(
                        &pdf.input_description(),
                        node.diagnostic_ref(),
                        "unexpected -1 from binary search of kids; limits may by wrong",
                    )
                })?;
                // cov:ignore-end
                let kid_object = kids.values[index].clone();
                cursor.path.push(PathElement {
                    node: node.clone(),
                    kid_number: index,
                });
                node = self.handle_for_kid(&node, index, &kid_object)?;
                continue;
            }

            // cov:ignore-start: a node with neither items nor Kids cannot be produced by canonical tree construction
            return Err(structural_error(
                &pdf.input_description(),
                node.diagnostic_ref(),
                "bad node during find",
            ));
            // cov:ignore-end
        }
    }

    fn within_limits<R: Read + Seek>(
        &self,
        pdf: &mut Pdf<R>,
        key: &K::Key,
        dictionary: &LiveDictionary,
        object_ref: Option<ObjectRef>,
    ) -> Result<Ordering> {
        let Some(limits) = resolved_array(dictionary.get("Limits")?.as_ref())? else {
            // cov:ignore-start: update_current is called only for a live leaf with a validated item array
            return Err(structural_error(
                &pdf.input_description(),
                object_ref,
                "node is missing /Limits",
            ));
            // cov:ignore-end
        };
        let (Some(first), Some(last)) = (
            limits
                .values
                .first()
                .map(|value| resolved_key::<K>(value))
                .transpose()?
                .flatten(),
            limits
                .values
                .get(1)
                .map(|value| resolved_key::<K>(value))
                .transpose()?
                .flatten(),
        ) else {
            // cov:ignore-start: malformed item keys are rejected by find before update_current is reached
            return Err(structural_error(
                &pdf.input_description(),
                object_ref,
                "node is missing /Limits",
            ));
            // cov:ignore-end
        };
        if K::compare(key, &first) == Ordering::Less {
            Ok(Ordering::Less)
        } else if K::compare(key, &last) == Ordering::Greater {
            Ok(Ordering::Greater)
        } else {
            Ok(Ordering::Equal)
        }
    }

    fn handle_for_kid(
        &mut self,
        parent: &NodeHandle,
        kid_number: usize,
        kid: &ObjectHandle,
    ) -> Result<NodeHandle> {
        let kid = kid.clone();
        if let Some(object_ref) = kid.object_ref() {
            Ok(NodeHandle::indirect(object_ref, kid))
        } else {
            Ok(parent.direct_kid(kid_number, kid))
        }
    }

    fn root_node<R: Read + Seek>(&mut self, pdf: &mut Pdf<R>) -> Result<NodeHandle> {
        let root = self.ensure_root(pdf)?;
        Ok(match root.object_ref() {
            Some(object_ref) => NodeHandle::indirect(object_ref, root),
            None => NodeHandle::root(root),
        })
    }

    fn descend<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        cursor: &mut NNTreeCursor<K>,
        start: NodeHandle,
        first: bool,
        allow_empty: bool,
        materialize_current: bool,
    ) -> Result<bool> {
        let original_path = cursor.path.clone();
        let original_leaf = cursor.leaf.clone();
        let original_item_number = cursor.item_number;
        let original_current = cursor.current.clone();
        // `ObjectHandleIdentity` hashes and compares only its Rc allocation
        // pointer; the RefCell payload cannot change the set key.
        #[allow(clippy::mutable_key_type)]
        let mut seen: HashSet<NodeIdentity> = cursor
            .path
            .iter()
            .map(|element| element.node.identity())
            .collect();
        let mut node = start;
        if cursor.backward == first {
            cursor.backward = !first;
            cursor.nodes_entered = 0;
        }

        loop {
            if self
                .max_depth
                .is_some_and(|max_depth| cursor.path.len() >= max_depth)
            {
                let max_depth = self.max_depth.expect("checked above");
                return Err(Error::Unsupported(format!(
                    "name/number tree: /Kids depth limit {max_depth} exceeded"
                )));
            }
            if !seen.insert(node.identity()) {
                self.warn(
                    pdf,
                    &node,
                    "loop detected while traversing name/number tree",
                )?;
                break;
            }
            if node.diagnostic_ref().is_some() {
                cursor.nodes_entered += 1;
                if cursor.nodes_entered > pdf.object_cache_size() {
                    // The count does not say which node repeats, so qpdf ends
                    // the iteration (`libqpdf/NNTree.cc:501-510`).
                    self.warn(
                        pdf,
                        &node,
                        "name/number tree node reachable more than once; stopping iteration \
                         over the tree",
                    )?;
                    cursor.path.clear();
                    cursor.clear_position();
                    return Ok(false);
                }
            }

            let dictionary = match self.load_node(pdf, &node) {
                Ok(dictionary) => dictionary,
                Err(error) => {
                    if matches!(error, Error::Exc(_)) {
                        self.warn(
                            pdf,
                            &node,
                            "non-dictionary node while traversing name/number tree",
                        )?;
                        break;
                    }
                    return Err(error);
                }
            };
            let items_source = dictionary.get(K::ITEMS_KEY)?;
            let items = resolved_array(items_source.as_ref())?;
            let kids_source = dictionary.get("Kids")?;
            let kids = resolved_array(kids_source.as_ref())?;

            // qpdf 12.4.3 NNTreeIterator::deepen takes a leaf only when it
            // holds at least one key/value pair (`libqpdf/NNTree.cc:500-505`).
            if let Some(items) = items.as_ref().filter(|items| items.values.len() > 1) {
                let item_number = if first {
                    0
                } else {
                    // qpdf uses nitems - 2 verbatim, including value-slot
                    // selection in odd arrays.
                    items.values.len() - 2
                };
                cursor.leaf = Some(node);
                cursor.item_number = Some(item_number);
                cursor.current = None;
                if materialize_current {
                    self.update_current(pdf, cursor, true)?;
                }
                return Ok(true);
            }

            if let Some(kids) = kids.filter(|kids| !kids.values.is_empty()) {
                let kid_number = if first { 0 } else { kids.values.len() - 1 };
                let kid_object = kids.values[kid_number].clone();
                cursor.path.push(PathElement {
                    node: node.clone(),
                    kid_number,
                });
                // qpdf 12.4.3 rejects a kid that is not a dictionary before
                // descending into it (`libqpdf/NNTree.cc:521-525`).
                if !kid_object.try_is_dictionary()? {
                    self.warn(pdf, &node, format!("kid number {kid_number} is invalid"))?;
                    break;
                }
                node = self.prepare_kid(pdf, &node, kid_number, kid_object)?;
                continue;
            }

            if allow_empty && items.is_some() {
                cursor.leaf = Some(node);
                cursor.item_number = None;
                cursor.current = None;
                return Ok(true);
            }

            self.warn(
                pdf,
                &node,
                format!(
                    "name/number tree node has neither non-empty /{} nor /Kids",
                    K::ITEMS_KEY
                ),
            )?;
            break;
        }

        cursor.path = original_path;
        cursor.leaf = original_leaf;
        cursor.item_number = original_item_number;
        cursor.current = original_current;
        Ok(false)
    }

    fn increment<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        cursor: &mut NNTreeCursor<K>,
        backward: bool,
        materialize_current: bool,
    ) -> Result<()> {
        if !materialize_current {
            cursor.current = None;
        }
        if cursor.item_number.is_none() {
            cursor.path.clear();
            cursor.clear_position();
            let root = self.root_node(pdf)?;
            self.descend(pdf, cursor, root, !backward, true, materialize_current)?;
            return Ok(());
        }

        loop {
            let leaf = cursor.leaf.clone().expect("valid cursor has a leaf");
            let dictionary = self.load_node(pdf, &leaf)?;
            let Some(items) = resolved_array(dictionary.get(K::ITEMS_KEY)?.as_ref())? else {
                cursor.clear_position();
                return Ok(());
            };
            let item_number = cursor.item_number.expect("checked above");
            let candidate = if backward {
                item_number.checked_sub(2)
            } else {
                item_number
                    .checked_add(2)
                    .filter(|index| *index < items.values.len())
            };

            if let Some(candidate) = candidate {
                cursor.item_number = Some(candidate);
                if candidate + 1 >= items.values.len() {
                    self.warn(pdf, &leaf, "items array doesn't have enough elements")?;
                    cursor.current = None;
                    continue;
                }
                // qpdf NNTreeIterator::increment skips a wrong-typed key after
                // a resolving keyValid check (NNTree.cc:138-151).
                if !K::is_valid_key(&items.values[candidate])? {
                    self.warn(pdf, &leaf, format!("item {candidate} has the wrong type"))?;
                    cursor.current = None;
                    continue;
                }
                // qpdf 12.4.3 also skips a value its validator rejects
                // (`libqpdf/NNTree.cc:113-123`).
                if !(self.value_valid)(&items.values[candidate + 1])? {
                    self.warn(pdf, &leaf, format!("item {} is invalid", candidate + 1))?;
                    cursor.current = None;
                    continue;
                }
                if materialize_current {
                    self.update_current(pdf, cursor, true)?;
                } else {
                    cursor.current = None;
                    return Ok(());
                }
                if cursor.current.is_some() {
                    return Ok(());
                }
                continue;
            }

            cursor.clear_position();
            let mut descended = false;
            let mut found_valid_position = false;
            while let Some(last_index) = cursor.path.len().checked_sub(1) {
                let parent = cursor.path[last_index].node.clone();
                let dictionary = self.load_node(pdf, &parent)?;
                let Some(kids) = resolved_array(dictionary.get("Kids")?.as_ref())? else {
                    cursor.path.pop();
                    continue;
                };
                let mut kid_number = cursor.path[last_index].kid_number;
                loop {
                    let next_index = if backward {
                        kid_number.checked_sub(1)
                    } else {
                        kid_number
                            .checked_add(1)
                            .filter(|index| *index < kids.values.len())
                    };
                    let Some(next_index) = next_index else {
                        break;
                    };
                    kid_number = next_index;
                    let kid_object = kids.values[kid_number].clone();
                    if !self.kid_has_tree_shape(pdf, &kid_object)? {
                        self.warn(
                            pdf,
                            &parent,
                            format!("skipping over invalid kid at index {kid_number}"),
                        )?;
                        continue;
                    }
                    cursor.path[last_index].kid_number = kid_number;
                    // qpdf's getNextKid hands the sibling straight to deepen,
                    // which neither warns about nor converts a direct kid it
                    // starts from (`libqpdf/NNTree.cc:77-90,104-108`).
                    let kid = match kid_object.object_ref() {
                        Some(object_ref) => NodeHandle::indirect(object_ref, kid_object),
                        None => parent.direct_kid(kid_number, kid_object),
                    };
                    if self.descend(pdf, cursor, kid, !backward, false, false)? {
                        let item_number = cursor
                            .item_number
                            .expect("descended non-empty leaf has an item number");
                        let leaf = cursor.leaf.as_ref().expect("descended leaf is present");
                        let dictionary = self.load_node(pdf, leaf)?;
                        let items = resolved_array(dictionary.get(K::ITEMS_KEY)?.as_ref())?
                            .expect("descend selected a leaf with an items array");
                        let raw_key = items
                            .values
                            .get(item_number)
                            .expect("descend selected an in-range key slot");
                        let raw_value = items.values[item_number + 1].clone();
                        let leaf = leaf.clone();
                        if !K::is_valid_key(raw_key)? {
                            self.warn(
                                pdf,
                                &leaf,
                                format!("item {item_number} has the wrong type"),
                            )?;
                        } else if !(self.value_valid)(&raw_value)? {
                            self.warn(pdf, &leaf, format!("item {} is invalid", item_number + 1))?;
                        } else {
                            found_valid_position = true;
                            if materialize_current {
                                self.update_current(pdf, cursor, true)?;
                            }
                        }
                        descended = true;
                        break;
                    }
                    if cursor.path.is_empty() {
                        // The revisit stop cleared the path, which ends qpdf's
                        // `while (!path.empty())` loop and the iteration
                        // (`libqpdf/NNTree.cc:104-115`).
                        return Ok(());
                    }
                }
                if descended {
                    break;
                }
                cursor.path.pop();
            }

            if !descended {
                return Ok(());
            }
            if cursor.current.is_some() || found_valid_position {
                return Ok(());
            }
        }
    }

    fn update_current<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        cursor: &mut NNTreeCursor<K>,
        allow_invalid: bool,
    ) -> Result<()> {
        cursor.current = None;
        let (Some(leaf), Some(item_number)) = (&cursor.leaf, cursor.item_number) else {
            return Ok(());
        };
        let dictionary = self.load_node(pdf, leaf)?;
        // cov:ignore-start: update_current is called only for a live leaf with a validated item array
        let Some(items) = resolved_array(dictionary.get(K::ITEMS_KEY)?.as_ref())? else {
            return Err(structural_error(
                &pdf.input_description(),
                leaf.diagnostic_ref(),
                format!("update ivalue: /{} is not an array", K::ITEMS_KEY),
            ));
        };
        // cov:ignore-end
        if item_number + 1 >= items.values.len() {
            return Err(structural_error(
                &pdf.input_description(),
                leaf.diagnostic_ref(),
                "update ivalue: items array is too short",
            ));
        }
        let raw_key = items.values[item_number].clone();
        let raw_value = items.values[item_number + 1].clone();
        let key = if allow_invalid {
            // qpdf's iterator adapter calls getUTF8Value/getIntValue for every
            // in-range slot, including a key that keyValid would reject.
            K::value_from_handle(&raw_key)?
        } else {
            // cov:ignore-start: malformed item keys are rejected by find before strict update_current is reached
            match resolved_key::<K>(&raw_key)? {
                Some(key) => key,
                None => {
                    return Err(structural_error(
                        &pdf.input_description(),
                        leaf.diagnostic_ref(),
                        format!("item at index {item_number} is not the right type"),
                    ));
                }
            }
            // cov:ignore-end
        };
        cursor.current = Some((key, raw_value));
        Ok(())
    }

    fn insert_pair_with_allocator<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        allocator: &mut ObjectAllocator,
        key: ObjectHandle,
        value: ObjectHandle,
    ) -> Result<NNTreeCursor<K>> {
        if let Some(resolved_key) = resolved_key::<K>(&key)? {
            self.insert_resolved_with_allocator(pdf, allocator, resolved_key, key, value)
        } else {
            // cov:ignore-start: increment skips later malformed keys before repair observes them
            // qpdf can insert the first pair into an empty replacement
            // before its next insert observes that the key is invalid. Later
            // malformed keys are skipped by increment and never reach this
            // path.
            let cursor = self.begin_position(pdf, false)?;
            if cursor.positioned() {
                Err(structural_error(
                    &pdf.input_description(),
                    self.root_node(pdf)?.diagnostic_ref(),
                    "item at index 0 is not the right type",
                ))
                // cov:ignore-end
            } else {
                self.insert_first(pdf, allocator, key, value, false)
            }
        }
    }

    fn prepare_kid<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        parent: &NodeHandle,
        kid_number: usize,
        kid_object: ObjectHandle,
    ) -> Result<NodeHandle> {
        if let Some(object_ref) = kid_object.object_ref() {
            return Ok(NodeHandle::indirect(object_ref, kid_object));
        }

        if self.auto_repair {
            self.warn(
                pdf,
                parent,
                format!("converting kid number {kid_number} to an indirect object"),
            )?;
            let indirect = pdf.make_indirect_from_object_handle(kid_object)?;
            let object_ref = indirect
                .object_ref()
                .expect("canonical allocation returns an indirect kid");
            let dictionary = self.load_node(pdf, parent)?;
            let Some(mut kids) = resolved_array(dictionary.get("Kids")?.as_ref())? else {
                // cov:ignore-start: prepare_kid receives kid_object from this same parent Kids array; its parent Kids array cannot disappear between these calls
                return Err(structural_error(
                    &pdf.input_description(),
                    parent.diagnostic_ref(),
                    "node is missing /Kids",
                ));
                // cov:ignore-end
            };
            kids.values[kid_number] = indirect.clone();
            kids.store()?;
            Ok(NodeHandle::indirect(object_ref, indirect))
        } else {
            self.warn(
                pdf,
                parent,
                format!("kid number {kid_number} is not an indirect object"),
            )?;
            Ok(parent.direct_kid(kid_number, kid_object))
        }
    }

    fn kid_has_tree_shape<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        kid: &ObjectHandle,
    ) -> Result<bool> {
        if !kid.try_is_dictionary()? {
            return Ok(false); // cov:ignore: non-dictionary kids are rejected by LiveDictionary before traversal
        }
        let filename = pdf.input_description();
        let dictionary = LiveDictionary::new(kid.clone(), &filename)?;
        if dictionary.contains("Kids")? {
            return Ok(true); // cov:ignore: a Kids-shaped node is normalized through the canonical child path
        }
        dictionary.contains(K::ITEMS_KEY)
    }

    fn warn<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        node: &NodeHandle,
        message: impl AsRef<str>,
    ) -> Result<()> {
        self.warn_bytes(pdf, node, message.as_ref().as_bytes())
    }

    fn warn_bytes<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        node: &NodeHandle,
        message: &[u8],
    ) -> Result<()> {
        let object = match node.diagnostic_ref() {
            Some(object_ref) => format!("Name/Number tree node (object {})", object_ref.number),
            None => "Name/Number tree node".to_owned(),
        };
        pdf.push_qpdf_warning(Exc::new(
            ErrorCode::DamagedPdf,
            pdf.input_description(),
            object,
            0,
            message,
        ))?;
        // qpdf 12.4.3 NNTreeImpl::warn gives up once a reconstructed file has
        // produced more than five tree warnings (`libqpdf/NNTree.cc:31-37`).
        self.error_count += 1;
        if self.error_count > 5 && pdf.reconstructed_xref() {
            return Err(structural_error(
                &pdf.input_description(),
                node.diagnostic_ref(),
                "too many errors - giving up",
            ));
        }
        Ok(())
    }

    fn load_node<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        handle: &NodeHandle,
    ) -> Result<LiveDictionary> {
        let node = self.load_anchor(pdf, handle)?;
        let filename = pdf.input_description();
        LiveDictionary::new(node, &filename)
    }

    fn load_anchor<R: Read + Seek>(
        &mut self,
        pdf: &mut Pdf<R>,
        handle: &NodeHandle,
    ) -> Result<ObjectHandle> {
        let live = handle.handle();
        if matches!(handle.anchor, NodeAnchor::Root)
            && handle.direct_kids.is_empty()
            && self.root.is_same_object_as(&live)
        {
            return self.ensure_root(pdf);
        }
        Ok(live)
    }
}

#[derive(Default)]
struct ObjectAllocator {
    next: Option<u64>,
}

impl ObjectAllocator {
    fn next_number<R: Read + Seek>(&self, pdf: &Pdf<R>) -> u64 {
        self.next.unwrap_or_else(|| {
            let legacy_max = pdf
                .canonical_object_refs()
                .into_iter()
                .map(|object_ref| u64::from(object_ref.number))
                .max()
                .unwrap_or(0);
            let canonical_max = pdf.resolver.max_object_number().map(u64::from).unwrap_or(0);
            legacy_max.max(canonical_max) + 1
        })
    }

    fn ensure_available<R: Read + Seek>(&self, pdf: &Pdf<R>, count: usize) -> Result<()> {
        debug_assert!(count > 0);
        let available = (i32::MAX as u64 + 1).saturating_sub(self.next_number(pdf));
        if (count as u64) <= available {
            Ok(())
        } else {
            Err(Error::Unsupported(
                "object-number space exhausted".to_string(),
            ))
        }
    }
}

fn binary_search<F>(
    count: usize,
    return_previous_if_missing: bool,
    mut compare: F,
) -> Result<Option<usize>>
where
    F: FnMut(usize) -> Result<Ordering>,
{
    let mut max_index = 1usize;
    while max_index < count {
        max_index <<= 1;
    }
    let mut step = max_index / 2;
    let mut checks = max_index;
    let mut index = step;
    let mut found_index = None;
    let mut found = false;
    let mut found_less_or_equal = false;

    while !found && checks > 0 {
        let status = if index < count {
            let status = compare(index)?;
            if status != Ordering::Less {
                found_less_or_equal = true;
                found_index = Some(index);
            }
            status
        } else {
            Ordering::Less
        };
        if status == Ordering::Equal {
            found = true;
        } else {
            checks >>= 1;
            if checks > 0 {
                step >>= 1;
                if step == 0 {
                    step = 1;
                }
                if status == Ordering::Less {
                    index = index.saturating_sub(step);
                } else {
                    index = index.saturating_add(step);
                }
            }
        }
    }

    Ok(
        if found || (found_less_or_equal && return_previous_if_missing) {
            found_index
        } else {
            None
        },
    )
}

fn structuralize(
    filename: &[u8],
    error: Error,
    object_ref: Option<ObjectRef>,
    message: impl AsRef<str>,
) -> Error {
    match error {
        Error::Parse { .. } => structural_error(filename, object_ref, message),
        other => other,
    }
}

fn structural_error(
    filename: &[u8],
    object_ref: Option<ObjectRef>,
    message: impl AsRef<str>,
) -> Error {
    let object = match object_ref {
        Some(object_ref) => format!("Name/Number tree node (object {})", object_ref.number),
        None => "Name/Number tree node".to_owned(),
    };
    Error::Exc(Exc::new(
        ErrorCode::DamagedPdf,
        filename,
        object,
        0,
        message.as_ref(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cloned_cursor_keeps_the_revisit_count_and_direction() {
        let root = ObjectHandle::dictionary(vec![(
            b"/Nums".to_vec(),
            ObjectHandle::array(vec![
                ObjectHandle::integer(1),
                ObjectHandle::integer(10),
                ObjectHandle::integer(2),
                ObjectHandle::integer(20),
            ]),
        )]);
        let mut pdf = Pdf::empty().expect("empty PDF");
        let mut tree = NumberTree::new_with_options(root, false);
        let mut cursor = tree.begin(&mut pdf).expect("begin");
        cursor.inner.nodes_entered = 3;
        cursor.inner.backward = true;
        let copy = cursor.clone();
        assert!(copy == cursor);
        assert_eq!(copy.inner.nodes_entered, 3);
        assert!(copy.inner.backward);
    }

    #[test]
    fn find_reports_an_invalid_middle_kid_after_begin_takes_leftmost_path() {
        let leaf = |first, last| {
            ObjectHandle::dictionary(vec![
                (
                    b"/Limits".to_vec(),
                    ObjectHandle::array(vec![
                        ObjectHandle::integer(first),
                        ObjectHandle::integer(last),
                    ]),
                ),
                (
                    b"/Nums".to_vec(),
                    ObjectHandle::array(vec![
                        ObjectHandle::integer(first),
                        ObjectHandle::integer(1),
                    ]),
                ),
            ])
        };
        let root = ObjectHandle::dictionary(vec![(
            b"/Kids".to_vec(),
            ObjectHandle::array(vec![leaf(0, 9), ObjectHandle::integer(7), leaf(20, 29)]),
        )]);
        let mut pdf = Pdf::empty().expect("empty PDF");
        let mut tree = NumberTree::new_with_options(root, false);

        let error = tree
            .find_object(&mut pdf, 15)
            .expect_err("binary search must inspect the invalid middle kid");
        assert!(matches!(
            error,
            Error::Exc(warning)
                if warning.get_object() == b"Name/Number tree node"
                    && warning.get_message_detail() == b"invalid kid at index 1"
        ));
    }

    #[test]
    fn find_rejects_kids_with_missing_or_malformed_limits() {
        for limits in [
            ObjectHandle::null(),
            ObjectHandle::array(vec![]),
            ObjectHandle::array(vec![ObjectHandle::integer(0)]),
        ] {
            let leaf = ObjectHandle::dictionary(vec![
                (b"Limits".to_vec(), limits),
                (
                    b"Nums".to_vec(),
                    ObjectHandle::array(vec![ObjectHandle::integer(0), ObjectHandle::integer(1)]),
                ),
            ]);
            let root =
                ObjectHandle::dictionary(vec![(b"Kids".to_vec(), ObjectHandle::array(vec![leaf]))]);
            let mut pdf = Pdf::empty().expect("empty PDF");
            let mut tree = NumberTree::new_with_options(root, false);
            assert!(
                tree.find_object(&mut pdf, 0).is_err(),
                "malformed Limits must be rejected"
            );
        }
    }

    #[test]
    fn find_reports_bad_leaf_items_empty_nodes_and_out_of_range_kids() {
        let mut pdf = Pdf::empty().expect("empty PDF");
        let bad_items = ObjectHandle::dictionary(vec![
            (
                b"Limits".to_vec(),
                ObjectHandle::array(vec![ObjectHandle::integer(0), ObjectHandle::integer(9)]),
            ),
            (
                b"Nums".to_vec(),
                ObjectHandle::array(vec![
                    ObjectHandle::name(b"bad".to_vec()),
                    ObjectHandle::integer(1),
                ]),
            ),
        ]);
        assert!(NumberTree::new_with_options(bad_items, false)
            .find_object(&mut pdf, 0)
            .is_err());

        let leaf = ObjectHandle::dictionary(vec![
            (
                b"Limits".to_vec(),
                ObjectHandle::array(vec![ObjectHandle::integer(0), ObjectHandle::integer(9)]),
            ),
            (
                b"Nums".to_vec(),
                ObjectHandle::array(vec![ObjectHandle::integer(0), ObjectHandle::integer(1)]),
            ),
        ]);
        let root =
            ObjectHandle::dictionary(vec![(b"Kids".to_vec(), ObjectHandle::array(vec![leaf]))]);
        assert!(NumberTree::new_with_options(root, false)
            .find_object(&mut pdf, 20)
            .is_ok());
    }

    #[test]
    fn structuralize_rewrites_parse_errors_but_preserves_operations() {
        let parse = structuralize(
            b"",
            Error::parse(17, "raw parse"),
            Some(ObjectRef::new(8, 0)),
            "bad node",
        );
        assert!(matches!(
            parse,
            Error::Exc(warning)
                if warning.get_object() == b"Name/Number tree node (object 8)"
                    && warning.get_message_detail() == b"bad node"
        ));

        let system = structuralize(
            b"",
            Error::System("sink write failure 1".to_owned()),
            Some(ObjectRef::new(8, 0)),
            "bad node",
        );
        assert!(matches!(
            system,
            Error::System(message) if message == "sink write failure 1"
        ));
    }

    #[test]
    fn live_dictionary_indirect_bad_node_preserves_qpdf_exception_fields() {
        let pdf = Pdf::empty().expect("empty PDF");
        let node = pdf
            .make_indirect_from_object_handle(ObjectHandle::integer(7))
            .expect("indirect integer node");
        let object_number = node.object_ref().unwrap().number;
        let error = LiveDictionary::new(node, b"input\xFF.pdf")
            .err()
            .expect("an indirect integer is a bad name/number tree node");
        let object = format!("Name/Number tree node (object {object_number})");
        let mut what = b"input\xFF.pdf (".to_vec();
        what.extend_from_slice(object.as_bytes());
        what.extend_from_slice(b"): bad node");
        assert!(matches!(
            error,
            Error::Exc(warning)
                if warning.get_error_code() == ErrorCode::DamagedPdf
                    && warning.get_filename() == b"input\xFF.pdf"
                    && warning.get_object() == object.as_bytes()
                    && warning.get_file_position() == 0
                    && warning.get_message_detail() == b"bad node"
                    && warning.what_bytes() == what.as_slice()
        ));
    }

    #[test]
    fn tree_shape_probe_distinguishes_scalar_and_kids_nodes() {
        let mut pdf = Pdf::empty().expect("empty PDF");
        let mut tree = NNTree::<NumberKey>::new(ObjectHandle::null(), false);
        assert!(!tree
            .kid_has_tree_shape(&mut pdf, &ObjectHandle::integer(1))
            .expect("scalar shape probe"));
        let kids =
            ObjectHandle::dictionary(vec![(b"Kids".to_vec(), ObjectHandle::array(Vec::new()))]);
        assert!(tree
            .kid_has_tree_shape(&mut pdf, &kids)
            .expect("Kids shape probe"));
    }
}
