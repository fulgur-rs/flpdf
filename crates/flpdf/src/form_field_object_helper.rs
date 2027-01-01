//! Provide live lookup and mutation for AcroForm field dictionaries.
//!
//! qpdf correspondence: `QPDFFormFieldObjectHelper.cc`.
//!
//!
//!
//! Parent-chain walks follow qpdf 12.4.4's `FormNode`: loop detection
//! starts only once a walk is ten nodes deep, keyed by raw `ObjGen` like
//! qpdf's `QPDFObjGen::set`, and every walk stops at
//! `FormNode::max_depth` ancestors (`libqpdf/QPDFFormFieldObjectHelper.cc:66-119`,
//! `libqpdf/qpdf/AcroForm.hh:361-362`). The depth bound also ends a cycle of
//! direct dictionaries, which `QPDFObjGen::set` cannot record.

use crate::object_handle::ObjectHandle;
use crate::qpdf_obj_gen::ObjGen;
use crate::{ObjectRef, Pdf, Result};
use std::collections::BTreeSet;
use std::io::{Read, Seek};

const NON_NAME_CHECKBOX_WARNING: &str =
    "ignoring attempt to set a checkbox field to a value whose type is not name";
const NON_NAME_RADIO_WARNING: &str =
    "ignoring attempt to set a radio button field to an object that is not a name";
const RADIO_BUTTON_SHAPE_WARNING: &str =
    "don't know how to set the value of this field as a radio button";
const BROKEN_RADIO_BUTTON_WARNING: &str = "unable to set the value of this radio button";
const BROKEN_CHECKBOX_WARNING: &str = "unable to set the value of this checkbox";

#[path = "form_field_object_helper/rendering.rs"]
mod rendering;

fn mark_field_node_seen(seen: &mut BTreeSet<ObjGen>, current: &ObjectHandle) -> bool {
    current
        .qpdf_obj_gen()
        .filter(|object_gen| object_gen.is_indirect())
        .map(|object_gen| seen.insert(object_gen))
        .unwrap_or(true)
}

/// One step of qpdf 12.4.4's `FormNode` walk guard,
/// `(++depth < 10 || seen.add(node)) && depth <= limit`.
fn form_node_step(
    depth: &mut usize,
    seen: &mut BTreeSet<ObjGen>,
    node: &ObjectHandle,
    limit: usize,
) -> bool {
    *depth += 1;
    (*depth < 10 || mark_field_node_seen(seen, node)) && *depth <= limit
}

/// The handle as a qpdf `FormNode`: present only when it resolves to a
/// dictionary (`BaseDictionary`'s constructor, `libqpdf/qpdf/QPDFObjectHandle_private.hh:237-246`).
fn form_node(handle: ObjectHandle) -> Result<Option<ObjectHandle>> {
    handle.try_dereference()?;
    Ok(handle.try_is_dictionary()?.then_some(handle))
}

/// `FormNode::Parent` (`libqpdf/qpdf/AcroForm.hh:393-397`).
fn form_node_parent(node: &ObjectHandle) -> Result<Option<ObjectHandle>> {
    form_node(node.try_get_key(b"/Parent")?)
}

/// Return a field's fully qualified name and whether it was truncated.
///
/// This is qpdf 12.4.4's `FormNode::fully_qualified_name`
/// (`libqpdf/QPDFFormFieldObjectHelper.cc:205-280`): the walk takes the
/// `/T` strings of the field and up to [`FORM_NODE_MAX_DEPTH`] ancestors.
pub(crate) fn form_node_fully_qualified_name(field: ObjectHandle) -> Result<(String, bool)> {
    let mut names = Vec::new();
    let mut node = form_node(field)?;
    let mut seen = BTreeSet::new();
    let mut depth = 0;
    while let Some(current) = node {
        if !form_node_step(&mut depth, &mut seen, &current, FORM_NODE_MAX_DEPTH + 1) {
            break;
        }
        let partial = current.try_get_key(b"/T")?;
        partial.try_dereference()?;
        if let Some(name) = partial.try_as_string()? {
            names.push(name);
        }
        node = form_node_parent(&current)?;
    }
    Ok(fully_qualified_name_from_partial_names(&names))
}

/// Typed access helper for a PDF AcroForm field or widget annotation
/// dictionary.
pub struct FormFieldObjectHelper<'a, R: Read + Seek + 'static> {
    field: ObjectHandle,
    pdf: &'a mut Pdf<R>,
}

impl<'a, R: Read + Seek> FormFieldObjectHelper<'a, R> {
    /// Construct a helper for the field at `field_ref`.
    ///
    /// The object is looked up through the document's canonical registry once;
    /// all later access is through this same live handle, matching qpdf's
    /// `QPDFFormFieldObjectHelper(QPDFObjectHandle)` constructor.
    pub fn new(field_ref: ObjectRef, pdf: &'a mut Pdf<R>) -> Self {
        let field = pdf.get_object_handle(field_ref);
        Self { field, pdf }
    }

    /// Construct a helper from a live field handle, preserving direct-object
    /// identity for qpdf's orphan-Widget fallback.
    pub fn from_object_handle(field: ObjectHandle, pdf: &'a mut Pdf<R>) -> Self {
        Self { field, pdf }
    }

    /// Return whether the referenced field object is PDF null.
    pub fn is_null(&mut self) -> Result<bool> {
        let field = self.dereferenced(self.field.clone())?;
        field.try_is_null()
    }

    /// Return this field's direct `/Parent` reference, if present.
    pub fn parent(&mut self) -> Result<Option<ObjectRef>> {
        self.direct_parent(self.field.clone())
    }

    /// Return this field's parent as a live object handle, or a null handle
    /// when no parent exists.
    ///
    /// Mirrors `QPDFFormFieldObjectHelper::getParent`
    /// (`libqpdf/QPDFFormFieldObjectHelper.cc:30-33`). Unlike the ref-valued
    /// [`Self::parent`] projection, this preserves the qpdf helper's direct
    /// object identity for callers that continue traversing the field tree.
    pub fn get_parent(&mut self) -> Result<ObjectHandle> {
        // `QPDFFormFieldObjectHelper::getParent` delegates directly to
        // `QPDFObjectHandle::getKey`, which resolves only the receiver and
        // leaves the returned child lazy (`QPDFFormFieldObjectHelper.cc:30-33`,
        // `QPDFObjectHandle.cc:978-988`). `try_get_key` preserves both the
        // contextual type warning for a non-dictionary receiver and the live
        // child identity for the next parent-chain iteration.
        self.field.try_get_key(b"/Parent")
    }

    /// Return the qpdf-shaped top-level field as a live handle and whether it
    /// differs from this field.
    ///
    /// Mirrors `QPDFFormFieldObjectHelper::getTopLevelField`
    /// (`libqpdf/QPDFFormFieldObjectHelper.cc:35-46`). The returned handle
    /// retains its raw `ObjGen` identity, including generations outside
    /// the valid `ObjectRef` projection.
    pub fn get_top_level_field(&mut self) -> Result<(ObjectHandle, bool)> {
        // qpdf 12.4.4 `FormNode::root_field`
        // (`libqpdf/QPDFFormFieldObjectHelper.cc:66-84`): a field that is
        // not a dictionary has no root field, which getTopLevelField returns
        // as null.
        let Some(mut root) = form_node(self.field.clone())? else {
            return Ok((ObjectHandle::null(), false));
        };
        let mut seen = BTreeSet::new();
        let mut depth = 0;
        let mut is_different = false;
        while let Some(parent) = form_node_parent(&root)? {
            if !form_node_step(&mut depth, &mut seen, &root, FORM_NODE_MAX_DEPTH) {
                break;
            }
            root = parent;
            is_different = true;
        }
        Ok((root, is_different))
    }

    /// Return an inheritable field value while preserving the selected
    /// qpdf-style handle identity.
    pub fn get_inheritable_field_value(&mut self, key: &[u8]) -> Result<Option<ObjectHandle>> {
        self.resolve_inherited_handle(key)
    }

    /// Return an inheritable PDF string as qpdf-style UTF-8 text.
    pub fn get_inheritable_field_value_as_string(&mut self, key: &[u8]) -> Result<String> {
        let value = self.resolve_inherited_handle(key)?;
        Ok(self.resolve_string_handle(value)?.unwrap_or_default())
    }

    /// Return an inheritable PDF name with its leading slash.
    pub fn get_inheritable_field_value_as_name(&mut self, key: &[u8]) -> Result<Vec<u8>> {
        Ok(self
            .resolve_inherited_name(self.field.clone(), key)?
            .map(|name| {
                let mut result = Vec::with_capacity(name.len() + 1);
                result.push(b'/');
                result.extend(name);
                result
            })
            .unwrap_or_default())
    }

    /// Return the inheritable `/FT` field type as qpdf-style name bytes,
    /// including the leading slash.
    pub fn get_field_type(&mut self) -> Result<Option<Vec<u8>>> {
        Ok(self
            .resolve_inherited_name(self.field.clone(), b"FT")?
            .map(|name| {
                let mut result = Vec::with_capacity(name.len() + 1);
                result.push(b'/');
                result.extend(name);
                result
            }))
    }

    /// Return the inheritable `/V` field value without discarding indirect
    /// identity.
    pub fn field_value(&mut self) -> Result<Option<ObjectHandle>> {
        self.resolve_inherited_handle(b"V")
    }

    /// Return the inheritable `/V` handle.
    pub fn field_value_handle(&mut self) -> Result<Option<ObjectHandle>> {
        self.field_value()
    }

    /// Return the indirect object reference selected by inherited `/V`.
    pub fn field_value_reference(&mut self) -> Result<Option<ObjectRef>> {
        Ok(self.field_value()?.and_then(|value| value.object_ref()))
    }

    /// Return the inheritable `/DV` field default value without discarding
    /// indirect identity.
    pub fn field_default_value(&mut self) -> Result<Option<ObjectHandle>> {
        self.resolve_inherited_handle(b"DV")
    }

    /// Return the inheritable `/DV` handle.
    pub fn field_default_value_handle(&mut self) -> Result<Option<ObjectHandle>> {
        self.field_default_value()
    }

    /// Return the inheritable `/V` field value.
    pub fn get_value(&mut self) -> Result<Option<ObjectHandle>> {
        self.field_value()
    }

    /// Return the inheritable `/V` as qpdf-style UTF-8 text.
    pub fn get_value_as_string(&mut self) -> Result<String> {
        self.get_inheritable_field_value_as_string(b"V")
    }

    /// Return the inheritable `/DV` field default value.
    pub fn get_default_value(&mut self) -> Result<Option<ObjectHandle>> {
        self.field_default_value()
    }

    /// Return the inheritable `/DV` as qpdf-style UTF-8 text.
    pub fn get_default_value_as_string(&mut self) -> Result<String> {
        self.get_inheritable_field_value_as_string(b"DV")
    }

    /// Return the inheritable `/Ff` field flags.
    pub fn field_flags(&mut self) -> Result<Option<i64>> {
        self.resolve_inherited_integer(self.field.clone(), b"Ff")
    }

    /// Return the inheritable `/Ff` flags, defaulting to zero.
    pub fn get_flags(&mut self) -> Result<i64> {
        Ok(self.field_flags()?.unwrap_or(0))
    }

    /// Return this field's `/T` partial name as qpdf-style UTF-8 text.
    pub fn get_partial_name(&mut self) -> Result<String> {
        self.string_key(self.field.clone(), b"T")
            .map(|value| value.unwrap_or_default())
    }

    /// Return the dotted `/T` name formed by this field and its parents.
    ///
    /// A name longer than 4096 UTF-8 bytes is replaced by its beginning,
    /// `-qpdf-truncated-`, and its end, and the walk stops 100 ancestors
    /// above the field.
    pub fn get_fully_qualified_name(&mut self) -> Result<String> {
        Ok(form_node_fully_qualified_name(self.field.clone())?.0)
    }

    /// Return `/TU`, or the fully qualified name when `/TU` is absent.
    pub fn get_alternative_name(&mut self) -> Result<String> {
        match self.string_key(self.field.clone(), b"TU")? {
            Some(name) => Ok(name),
            None => self.get_fully_qualified_name(),
        }
    }

    /// Return `/TM`, then `/TU`, then the fully qualified name.
    pub fn get_mapping_name(&mut self) -> Result<String> {
        match self.string_key(self.field.clone(), b"TM")? {
            Some(name) => Ok(name),
            None => self.get_alternative_name(),
        }
    }

    /// Return the default appearance string, inheriting `/DA` from the field
    /// tree and then falling back to `/AcroForm`.
    pub fn get_default_appearance(&mut self) -> Result<String> {
        if let Some(value) = self.resolve_inherited_handle(b"DA")? {
            if let Some(value) = self.resolve_string_handle(Some(value))? {
                return Ok(value);
            }
        }
        let value = self.acroform_value(b"DA")?;
        Ok(self.resolve_string_handle(value)?.unwrap_or_default())
    }

    /// Return the document-level `/AcroForm/DR` handle.
    ///
    /// qpdf deliberately does not inherit `/DR` through the field tree.
    pub fn get_default_resources(&mut self) -> Result<Option<ObjectHandle>> {
        self.acroform_value(b"DR")
    }

    /// Return the quadding value, inheriting `/Q` and then falling back to
    /// `/AcroForm/Q`. Missing or non-integer values are zero as in qpdf.
    pub fn get_quadding(&mut self) -> Result<i64> {
        if let Some(value) = self.resolve_inherited_handle(b"Q")? {
            if let Some(value) = self.dereferenced(value)?.try_as_integer()? {
                return Ok(value);
            }
        }
        Ok(self
            .acroform_value(b"Q")?
            .map(|value| self.dereferenced(value))
            .transpose()?
            .map(|value| value.try_as_integer())
            .transpose()?
            .flatten()
            .unwrap_or(0))
    }

    /// Return whether this field is a text field (`/FT /Tx`).
    pub fn is_text(&mut self) -> Result<bool> {
        Ok(self.get_field_type()?.as_deref() == Some(b"/Tx"))
    }

    /// Return whether this field is a checkbox button.
    pub fn is_checkbox(&mut self) -> Result<bool> {
        Ok(self.get_field_type()?.as_deref() == Some(b"/Btn")
            && self.field_flags()?.unwrap_or(0) & ((1 << 15) | (1 << 16)) == 0)
    }

    /// Return whether this checkbox has an on-state value.
    pub fn is_checked(&mut self) -> Result<bool> {
        if !self.is_checkbox()? {
            return Ok(false);
        }
        let Some(value) = self.field_value()? else {
            return Ok(false);
        };
        let value = self.dereferenced(value)?;
        Ok(value.try_as_name()?.is_some_and(|value| value != b"Off"))
    }

    /// Return whether this field is a radio button (`/Btn`, flag bit 16).
    pub fn is_radio_button(&mut self) -> Result<bool> {
        Ok(self.get_field_type()?.as_deref() == Some(b"/Btn")
            && self.field_flags()?.unwrap_or(0) & (1 << 15) == 1 << 15)
    }

    /// Return whether this field is a pushbutton (`/Btn`, flag bit 17).
    pub fn is_pushbutton(&mut self) -> Result<bool> {
        Ok(self.get_field_type()?.as_deref() == Some(b"/Btn")
            && self.field_flags()?.unwrap_or(0) & (1 << 16) == 1 << 16)
    }

    /// Return whether this field is a choice field (`/FT /Ch`).
    pub fn is_choice(&mut self) -> Result<bool> {
        Ok(self.get_field_type()?.as_deref() == Some(b"/Ch"))
    }

    /// Return qpdf's choice labels for a choice field.
    pub fn get_choices(&mut self) -> Result<Vec<String>> {
        if !self.is_choice()? {
            return Ok(Vec::new());
        }
        let Some(options) = self.resolve_inherited_handle(b"Opt")? else {
            return Ok(Vec::new());
        };
        let options = self.dereferenced(options)?;
        let Some(items) = options.try_as_array()? else {
            return Ok(Vec::new());
        };

        // qpdf 12.4.3 also takes the display string (the second element)
        // of an `[export display]` pair (`QPDFFormFieldObjectHelper.cc:398-407`).
        let mut choices = Vec::new();
        for item in items {
            let item = self.dereferenced(item)?;
            if let Some(value) = self.resolve_string_handle(Some(item.clone()))? {
                choices.push(value);
            } else if item.try_is_array()? && item.try_get_array_n_items()? == 2 {
                let display = item.try_get_array_item(1)?;
                if let Some(value) = self.resolve_string_handle(Some(display))? {
                    choices.push(value);
                }
            }
        }
        Ok(choices)
    }

    /// Replace a direct attribute on this field dictionary.
    pub fn set_field_attribute(&mut self, key: &[u8], value: ObjectHandle) -> Result<()> {
        self.set_direct_attribute(&self.field.clone(), key, value)
    }

    /// Replace a direct string attribute using qpdf's Unicode-string encoding.
    pub fn set_field_attribute_string(&mut self, key: &[u8], value: &str) -> Result<()> {
        self.set_field_attribute(
            key,
            ObjectHandle::string(crate::pdf_string::new_unicode_string(value.as_bytes())),
        )
    }

    /// Set the field's `/V` value using qpdf's default `need_appearances` value.
    ///
    /// This matches `QPDFFormFieldObjectHelper::setV(value, need_appearances = true)`
    /// (`include/qpdf/QPDFFormFieldObjectHelper.hh:173`).
    pub fn set_value(&mut self, value: ObjectHandle) -> Result<()> {
        self.set_value_with_options(value, true)
    }

    /// Set the field's `/V` value using qpdf's form-field dispatch and an
    /// explicit `/NeedAppearances` choice.
    pub fn set_value_with_options(
        &mut self,
        value: ObjectHandle,
        need_appearances: bool,
    ) -> Result<()> {
        let value = self.dereferenced(value)?;
        if self.get_field_type()?.as_deref() == Some(b"/Btn") {
            if self.is_checkbox()? {
                if let Some(name) = value.try_as_name()? {
                    self.set_checkbox_value(name != b"Off")?;
                } else {
                    self.field.warn_if_possible(NON_NAME_CHECKBOX_WARNING)?;
                }
            } else if self.is_radio_button()? {
                if let Some(name) = value.try_as_name()? {
                    self.set_radio_button_value(self.field.clone(), &name)?;
                } else {
                    self.field.warn_if_possible(NON_NAME_RADIO_WARNING)?;
                }
            } else if self.is_pushbutton()? {
                self.field
                    .warn_if_possible("ignoring attempt set the value of a pushbutton field")?;
            }
            return Ok(());
        }

        let value = if let Some(string) = value.as_string() {
            ObjectHandle::string(crate::pdf_string::new_unicode_string(
                &crate::pdf_string::utf8_value(&string),
            ))
        } else {
            value
        };
        self.set_field_attribute(b"V", value)?;
        if need_appearances {
            self.set_need_appearances()?;
        }
        Ok(())
    }

    /// Set `/V` from UTF-8 text using qpdf's Unicode-string encoding and its
    /// default `need_appearances = true`.
    ///
    /// This matches `QPDFFormFieldObjectHelper::setV(utf8_value,
    /// need_appearances = true)` (`include/qpdf/QPDFFormFieldObjectHelper.hh:178`).
    pub fn set_value_string(&mut self, value: &str) -> Result<()> {
        self.set_value_string_with_options(value, true)
    }

    /// Set `/V` from UTF-8 text with an explicit `/NeedAppearances` choice.
    pub fn set_value_string_with_options(
        &mut self,
        value: &str,
        need_appearances: bool,
    ) -> Result<()> {
        self.set_value_with_options(
            ObjectHandle::string(crate::pdf_string::new_unicode_string(value.as_bytes())),
            need_appearances,
        )
    }

    /// Generate a normal appearance for `widget_ref` from this field's value.
    pub fn generate_appearance_for(&mut self, widget_ref: ObjectRef) -> Result<Option<ObjectRef>> {
        let widget = self.pdf.get_object_handle(widget_ref);
        self.generate_appearance_for_handle(widget)
    }

    /// Generate a normal appearance for a live Widget handle from this
    /// field's value. This is the handle-native counterpart of
    /// [`Self::generate_appearance_for`] and also accepts direct orphan
    /// widgets.
    pub(crate) fn generate_appearance_for_handle(
        &mut self,
        widget: ObjectHandle,
    ) -> Result<Option<ObjectRef>> {
        match self.get_field_type()?.as_deref() {
            Some(b"/Tx") => {
                rendering::render_text_field_canonical_handles(self.pdf, self.field.clone(), widget)
            }
            Some(b"/Ch") => rendering::render_choice_field_canonical_handles(
                self.pdf,
                self.field.clone(),
                widget,
            ),
            _ => Ok(None),
        }
    }

    /// Clear `/AcroForm/NeedAppearances` after a document appearance pass.
    pub fn clear_need_appearances_after_generation(pdf: &mut Pdf<R>) -> Result<()> {
        let root = pdf.trailer_key_handle(b"Root");
        if root.try_is_null()? {
            return Ok(());
        }
        let acroform = root.try_get_key(b"/AcroForm")?;
        if !acroform.try_is_dictionary()? {
            return Ok(());
        }
        let need_appearances = acroform.try_get_key(b"/NeedAppearances")?;
        need_appearances.try_dereference()?;
        if need_appearances.as_boolean() != Some(true) {
            return Ok(());
        }
        acroform.remove_key(b"/NeedAppearances")?;
        Ok(())
    }

    fn set_need_appearances(&mut self) -> Result<()> {
        crate::AcroFormDocumentHelper::new(self.pdf)?.set_need_appearances(true)
    }

    fn set_checkbox_value(&mut self, checked: bool) -> Result<()> {
        let annotation = self.appearance_annotation(self.field.clone())?;
        let on_value = self.checkbox_state(annotation.as_ref(), checked)?;
        let value = ObjectHandle::name(on_value);
        self.set_field_attribute(b"/V", value.clone())?;
        if let Some(annotation) = annotation {
            self.set_direct_attribute(&annotation, b"/AS", value)?;
        } else {
            self.field.warn_if_possible(BROKEN_CHECKBOX_WARNING)?;
        }
        Ok(())
    }

    fn checkbox_state(
        &mut self,
        annotation: Option<&ObjectHandle>,
        checked: bool,
    ) -> Result<Vec<u8>> {
        if !checked {
            return Ok(b"Off".to_vec());
        }
        Ok(annotation
            .map(|dictionary| self.normal_appearance_names(dictionary))
            .transpose()?
            .and_then(|names| names.into_iter().find(|name| name != b"Off"))
            .unwrap_or_else(|| b"Yes".to_vec()))
    }

    fn set_radio_button_value(&mut self, field: ObjectHandle, value: &[u8]) -> Result<()> {
        let field = self.dereferenced(field)?;

        let parent = self.dereferenced(field.try_get_key(b"/Parent")?)?;
        if !parent.try_is_null()? {
            if let Some(parent_dict) = self.dictionary_handle_for(parent.clone())? {
                let parent_parent = self.dereferenced(parent_dict.try_get_key(b"/Parent")?)?;
                if parent_parent.try_is_null()? && self.is_radio_for(parent_dict.clone())? {
                    return self.set_radio_button_value(parent_dict, value);
                }
            }
        }

        let parent_is_null = parent.try_is_null()?;
        let kids = self.dereferenced(field.try_get_key(b"/Kids")?)?;
        if !parent_is_null {
            field.warn_if_possible(RADIO_BUTTON_SHAPE_WARNING)?;
            return Ok(());
        }

        let Some(items) = kids.try_as_array()? else {
            field.warn_if_possible(RADIO_BUTTON_SHAPE_WARNING)?;
            return Ok(());
        };
        self.set_direct_attribute(&field, b"/V", ObjectHandle::name(value.to_vec()))?;
        self.update_radio_kids(items, value, &field)
    }

    fn update_radio_kids(
        &mut self,
        kids: Vec<ObjectHandle>,
        value: &[u8],
        warning_handle: &ObjectHandle,
    ) -> Result<()> {
        for kid in kids {
            self.update_radio_kid(kid, value, warning_handle)?;
        }
        Ok(())
    }

    /// qpdf looks one level below a radio child that has no `/AP`; it does
    /// not recurse beyond that child field.
    fn update_radio_kid(
        &mut self,
        kid: ObjectHandle,
        value: &[u8],
        warning_handle: &ObjectHandle,
    ) -> Result<()> {
        let kid = self.dereferenced(kid)?;
        if !kid.try_is_dictionary()? {
            warning_handle.warn_if_possible(BROKEN_RADIO_BUTTON_WARNING)?;
            return Ok(());
        }
        if self.has_non_null_appearance(&kid)? {
            let state = self.radio_state(&kid, value)?;
            self.set_direct_attribute(&kid, b"/AS", ObjectHandle::name(state))?;
            return Ok(());
        }

        let grandkids = self.dereferenced(kid.try_get_key(b"/Kids")?)?;
        if let Some(items) = grandkids.try_as_array()? {
            if !self.update_first_radio_widget(items, value)? {
                warning_handle.warn_if_possible(BROKEN_RADIO_BUTTON_WARNING)?;
            }
        } else {
            warning_handle.warn_if_possible(BROKEN_RADIO_BUTTON_WARNING)?;
        }
        Ok(())
    }

    fn update_first_radio_widget(&mut self, kids: Vec<ObjectHandle>, value: &[u8]) -> Result<bool> {
        for widget in kids {
            if self.update_radio_widget(widget, value)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn update_radio_widget(&mut self, widget: ObjectHandle, value: &[u8]) -> Result<bool> {
        let widget = self.dereferenced(widget)?;
        if !widget.try_is_dictionary()? || !self.has_non_null_appearance(&widget)? {
            return Ok(false);
        }
        let state = self.radio_state(&widget, value)?;
        self.set_direct_attribute(&widget, b"/AS", ObjectHandle::name(state))?;
        Ok(true)
    }

    fn radio_state(&mut self, widget: &ObjectHandle, value: &[u8]) -> Result<Vec<u8>> {
        let names = self.normal_appearance_names(widget)?;
        Ok(if names.iter().any(|name| name == value) {
            value.to_vec()
        } else {
            b"Off".to_vec()
        })
    }

    /// Locate the widget annotation to mutate `/AS` on: the field itself if
    /// it carries a non-null `/AP`, else the first `/Kids` child that does.
    /// Mirrors qpdf's `setCheckBoxValue` (`QPDFFormFieldObjectHelper.cc:416-462`),
    /// which operates on the resulting `QPDFObjectHandle` (`annot`) directly
    /// regardless of whether it is a direct or indirect object -- unlike an
    /// earlier version of this helper, this must not require an object
    /// number, or a direct field/widget's `/AS` silently never gets synced.
    fn appearance_annotation(&mut self, start: ObjectHandle) -> Result<Option<ObjectHandle>> {
        let field = self.dereferenced(start)?;
        if self.has_non_null_appearance(&field)? {
            return Ok(Some(field));
        }

        let kids = self.dereferenced(field.try_get_key(b"/Kids")?)?;
        let Some(items) = kids.try_as_array()? else {
            return Ok(None);
        };
        for kid in items {
            let kid = self.dereferenced(kid)?;
            if !kid.try_is_dictionary()? {
                continue;
            }
            if self.has_non_null_appearance(&kid)? {
                return Ok(Some(kid));
            }
        }
        Ok(None)
    }

    /// Any non-null `/AP` makes a radio candidate a widget, even when its
    /// appearance dictionary is malformed.
    fn has_non_null_appearance(&mut self, dictionary: &ObjectHandle) -> Result<bool> {
        let appearance = self.dereferenced(dictionary.try_get_key(b"/AP")?)?;
        Ok(!appearance.try_is_null()?)
    }

    fn normal_appearance_names(&mut self, dictionary: &ObjectHandle) -> Result<Vec<Vec<u8>>> {
        let appearance = self.dereferenced(dictionary.try_get_key(b"/AP")?)?;
        let normal = self.dereferenced(appearance.try_get_key(b"/N")?)?;
        let Some(entries) = normal.try_as_dictionary()? else {
            return Ok(Vec::new());
        };
        Ok(entries
            .keys()
            .filter_map(|key| key.strip_prefix(b"/").map(ToOwned::to_owned))
            .collect())
    }

    fn set_direct_attribute(
        &mut self,
        target: &ObjectHandle,
        key: &[u8],
        value: ObjectHandle,
    ) -> Result<()> {
        let Some(dictionary) = self.dictionary_handle_for(target.clone())? else {
            return Ok(());
        };
        let key = crate::object_handle::canonical_dictionary_key(key);
        dictionary.replace_key(&key, value)?;
        Ok(())
    }

    fn dictionary_handle_for(&mut self, handle: ObjectHandle) -> Result<Option<ObjectHandle>> {
        let handle = self.dereferenced(handle)?;
        if handle.try_is_dictionary()? {
            Ok(Some(handle))
        } else {
            Ok(None)
        }
    }

    fn is_radio_for(&mut self, field: ObjectHandle) -> Result<bool> {
        Ok(
            self.field_type_for(field.clone())?.as_deref() == Some(b"/Btn")
                && self.resolve_inherited_integer(field, b"Ff")?.unwrap_or(0) & (1 << 15)
                    == 1 << 15,
        )
    }

    fn field_type_for(&mut self, field: ObjectHandle) -> Result<Option<Vec<u8>>> {
        Ok(self.resolve_inherited_name(field, b"FT")?.map(|name| {
            let mut result = Vec::with_capacity(name.len() + 1);
            result.push(b'/');
            result.extend(name);
            result
        }))
    }

    fn acroform_value(&mut self, key: &[u8]) -> Result<Option<ObjectHandle>> {
        let root = self.pdf.trailer_key_handle(b"Root");
        let root = self.dereferenced(root)?;
        if root.try_is_null()? || !root.try_is_dictionary()? {
            return Ok(None);
        }
        let acroform = self.dereferenced(root.try_get_key(b"/AcroForm")?)?;
        if !acroform.try_is_dictionary()? {
            return Ok(None);
        }
        let key = crate::object_handle::canonical_dictionary_key(key);
        let value = self.dereferenced(acroform.try_get_key(&key)?)?;
        // A live qpdf parse never stores a bare reference as an object's
        // value. Keep the document-level accessor on the same null/dictionary
        // boundary as qpdf without exposing any separate reference value.
        Ok((!value.try_is_null()?).then_some(value))
    }

    fn utf8_string(value: &[u8]) -> String {
        String::from_utf8_lossy(&crate::pdf_string::utf8_value(value)).into_owned()
    }

    fn direct_parent(&mut self, field: ObjectHandle) -> Result<Option<ObjectRef>> {
        let field = self.dereferenced(field)?;
        if !field.try_is_dictionary()? {
            return Ok(None);
        }
        let parent = self.dereferenced(field.try_get_key(b"/Parent")?)?;
        if parent.try_is_null()? {
            return Ok(None);
        }
        Ok(parent.object_ref())
    }

    fn resolve_inherited_name(
        &mut self,
        field: ObjectHandle,
        key: &[u8],
    ) -> Result<Option<Vec<u8>>> {
        let Some(value) = self.resolve_inherited_handle_from(field, key)? else {
            return Ok(None);
        };
        self.dereferenced(value)?.try_as_name()
    }

    fn resolve_inherited_handle(&mut self, key: &[u8]) -> Result<Option<ObjectHandle>> {
        self.resolve_inherited_handle_from(self.field.clone(), key)
    }

    /// qpdf 12.4.4 `FormNode::inheritable_value` and `FormNode::inherited`
    /// (`libqpdf/qpdf/AcroForm.hh:455-462`,
    /// `libqpdf/QPDFFormFieldObjectHelper.cc:92-108`).
    fn resolve_inherited_handle_from(
        &mut self,
        field: ObjectHandle,
        key: &[u8],
    ) -> Result<Option<ObjectHandle>> {
        let key = crate::object_handle::canonical_dictionary_key(key);
        let Some(mut node) = form_node(field)? else {
            return Ok(None);
        };
        let value = self.dereferenced(node.try_get_key(&key)?)?;
        if !value.try_is_null()? {
            return Ok(Some(value));
        }
        let mut seen = BTreeSet::new();
        let mut depth = 0;
        while let Some(parent) = form_node_parent(&node)? {
            if !form_node_step(&mut depth, &mut seen, &node, FORM_NODE_MAX_DEPTH) {
                break;
            }
            node = parent;
            let value = self.dereferenced(node.try_get_key(&key)?)?;
            if !value.try_is_null()? {
                return Ok(Some(value));
            }
        }
        Ok(None)
    }

    fn resolve_inherited_integer(
        &mut self,
        field: ObjectHandle,
        key: &[u8],
    ) -> Result<Option<i64>> {
        let Some(value) = self.resolve_inherited_handle_from(field, key)? else {
            return Ok(None);
        };
        Ok(Some(
            self.dereferenced(value)?.try_as_integer()?.unwrap_or(0),
        ))
    }

    fn string_key(&mut self, field: ObjectHandle, key: &[u8]) -> Result<Option<String>> {
        let field = self.dereferenced(field)?;
        if !field.try_is_dictionary()? {
            return Ok(None);
        }
        self.resolve_string_handle(Some(
            field.try_get_key(&crate::object_handle::canonical_dictionary_key(key))?,
        ))
    }

    fn resolve_string_handle(&mut self, value: Option<ObjectHandle>) -> Result<Option<String>> {
        let Some(value) = value else {
            return Ok(None);
        };
        let value = self.dereferenced(value)?;
        Ok(value.as_string().map(|value| Self::utf8_string(&value)))
    }

    fn dereferenced(&mut self, handle: ObjectHandle) -> Result<ObjectHandle> {
        handle.try_dereference()?;
        Ok(handle)
    }
}

/// The greatest depth of a field below its root field that qpdf processes
/// (qpdf 12.4.4 `FormNode::max_depth`, `libqpdf/qpdf/AcroForm.hh:361-362`).
pub(crate) const FORM_NODE_MAX_DEPTH: usize = 100;

/// The length in UTF-8 bytes of the longest fully qualified name qpdf reports
/// (qpdf 12.4.4 `FormNode::max_name_length`, `libqpdf/qpdf/AcroForm.hh:364-367`).
pub(crate) const FORM_NODE_MAX_NAME_LENGTH: usize = 4096;

/// The length of a text string without its byte order mark, if any.
fn body_length(text: &[u8]) -> usize {
    text.len()
        - if crate::qutil::is_utf16(text) {
            2
        } else if crate::qutil::is_explicit_utf8(text) {
            3
        } else {
            0
        }
}

/// Convert up to `len` bytes of a text string, starting `pos` bytes after its
/// byte order mark, if any, to UTF-8, as `utf8_value` converts the whole
/// string.
fn text_to_utf8(text: &[u8], pos: usize, len: Option<usize>) -> Vec<u8> {
    let slice = |body: &[u8]| -> Vec<u8> {
        let body = &body[pos..];
        match len {
            Some(len) if len < body.len() => body[..len].to_vec(),
            _ => body.to_vec(),
        }
    };
    if crate::qutil::is_utf16(text) {
        let mut utf16 = text[..2].to_vec();
        utf16.extend(slice(&text[2..]));
        crate::qutil::utf16_to_utf8(&utf16)
    } else if crate::qutil::is_explicit_utf8(text) {
        slice(&text[3..])
    } else {
        crate::qutil::pdf_doc_to_utf8(&slice(text))
    }
}

fn is_continuation_byte(byte: u8) -> bool {
    byte & 0xc0 == 0x80
}

/// At most the first `n` bytes of `s`, without splitting a UTF-8 character.
fn utf8_prefix(s: &[u8], mut n: usize) -> &[u8] {
    if s.len() <= n {
        return s;
    }
    while n > 0 && is_continuation_byte(s[n]) {
        n -= 1;
    }
    &s[..n]
}

/// At most the last `n` bytes of `s`, without splitting a UTF-8 character.
fn utf8_suffix(s: &[u8], n: usize) -> &[u8] {
    if s.len() <= n {
        return s;
    }
    let mut start = s.len() - n;
    while start < s.len() && is_continuation_byte(s[start]) {
        start += 1;
    }
    &s[start..]
}

/// Join the partial names of a field and its ancestors into its fully
/// qualified name, and report whether it had to be truncated.
///
/// `names` holds the raw `/T` strings from the field up to its root field.
/// This is qpdf 12.4.4's `FormNode::fully_qualified_name` after its walk
/// (`libqpdf/QPDFFormFieldObjectHelper.cc:205-280`): a name longer than
/// [`FORM_NODE_MAX_NAME_LENGTH`] bytes becomes its beginning, then
/// `-qpdf-truncated-`, then its end, and names whose raw lengths already
/// exceed twice that are converted only as far as the ends need.
pub(crate) fn fully_qualified_name_from_partial_names(names: &[Vec<u8>]) -> (String, bool) {
    const END_LENGTH: usize = FORM_NODE_MAX_NAME_LENGTH / 3;
    // Convert this many raw bytes of a long /T for an end of the truncated
    // form: two per UTF-8 byte covers UTF-16, and the extra bytes keep a
    // character broken at the cut out of the end.
    const CUT_LENGTH: usize = 2 * END_LENGTH + 4;

    let mut raw_length: usize = names.iter().map(|name| body_length(name)).sum();
    if !names.is_empty() {
        raw_length += names.len() - 1; // the periods
    }

    let mut first: Vec<u8>;
    let mut last: Vec<u8>;
    if raw_length <= 2 * FORM_NODE_MAX_NAME_LENGTH {
        let mut result: Vec<u8> = Vec::new();
        for name in names {
            if !result.is_empty() {
                result.insert(0, b'.');
            }
            let mut joined = crate::pdf_string::utf8_value(name);
            joined.extend_from_slice(&result);
            result = joined;
        }
        if result.len() <= FORM_NODE_MAX_NAME_LENGTH {
            return (String::from_utf8_lossy(&result).into_owned(), false);
        }
        first = result.clone();
        last = result;
    } else {
        // The name is too long whatever its encoding, so convert only
        // enough of it for the ends. A /T cut short is the last one an end
        // uses, since the text next to it is missing.
        first = Vec::new();
        for name in names.iter().rev() {
            if first.len() >= END_LENGTH {
                break;
            }
            if !first.is_empty() {
                first.push(b'.');
            }
            first.extend(text_to_utf8(name, 0, Some(CUT_LENGTH)));
            if body_length(name) > CUT_LENGTH {
                break;
            }
        }
        last = Vec::new();
        for name in names {
            if last.len() >= END_LENGTH {
                break;
            }
            let length = body_length(name);
            let mut start = length.saturating_sub(CUT_LENGTH);
            // Start on an even byte to keep UTF-16 code units whole.
            start += start % 2;
            if !last.is_empty() {
                last.insert(0, b'.');
            }
            let mut joined = text_to_utf8(name, start, None);
            joined.extend_from_slice(&last);
            last = joined;
            if start > 0 {
                break;
            }
        }
    }
    let mut result = utf8_prefix(&first, END_LENGTH).to_vec();
    result.extend_from_slice(b"-qpdf-truncated-");
    result.extend_from_slice(utf8_suffix(&last, END_LENGTH));
    (String::from_utf8_lossy(&result).into_owned(), true)
}

#[cfg(test)]
mod tests {
    use super::{mark_field_node_seen, FormFieldObjectHelper};
    use crate::object_handle::{ObjectHandle, ObjectValue};
    use crate::{ObjectRef, Pdf};
    use std::collections::BTreeSet;

    #[test]
    fn qpdf_seen_set_ignores_direct_handles_and_tracks_indirect_identity() {
        let mut seen = BTreeSet::new();

        assert!(mark_field_node_seen(&mut seen, &ObjectHandle::integer(1)));
        assert!(mark_field_node_seen(&mut seen, &ObjectHandle::integer(1)));

        let first = ObjectHandle::new_indirect_unresolved(ObjectRef::new(10, 0), -1);
        let same_object = ObjectHandle::new_indirect_unresolved(ObjectRef::new(10, 0), -1);
        assert!(mark_field_node_seen(&mut seen, &first));
        assert!(!mark_field_node_seen(&mut seen, &same_object));
    }

    #[test]
    fn qpdf_seen_set_tracks_a_raw_generation_identity() {
        let mut seen = BTreeSet::new();
        let raw = ObjectHandle::new_indirect_unresolved(ObjectRef::new(10, 65_535), -1);

        assert!(mark_field_node_seen(&mut seen, &raw));
        assert!(!mark_field_node_seen(&mut seen, &raw));
    }

    #[test]
    fn a_scalar_parent_is_not_a_parent_field() {
        let mut pdf = Pdf::empty().expect("empty PDF should open");
        let field = pdf.get_object_handle(ObjectRef::new(17, 0));
        field.set_resolved(ObjectValue::Dictionary(
            [
                (b"/T".to_vec(), ObjectHandle::string(b"field".to_vec())),
                (b"/Parent".to_vec(), ObjectHandle::integer(42)),
            ]
            .into_iter()
            .collect(),
        ));

        let mut helper = FormFieldObjectHelper::from_object_handle(field, &mut pdf);
        let (top_level, is_different) = helper
            .get_top_level_field()
            .expect("a scalar parent ends the top-level walk");
        drop(helper);

        // qpdf 12.4.4's FormNode::Parent is only a dictionary, so the field
        // is its own root field and nothing warns.
        assert_eq!(top_level.object_ref(), Some(ObjectRef::new(17, 0)));
        assert!(!is_different);
        assert!(pdf.get_warnings().is_empty());
    }

    #[test]
    fn top_level_null_field_returns_null_without_a_type_warning() {
        let mut pdf = Pdf::empty().expect("empty PDF should open");
        let mut helper = FormFieldObjectHelper::from_object_handle(ObjectHandle::null(), &mut pdf);

        let (top_level, is_different) = helper
            .get_top_level_field()
            .expect("qpdf getKeyIfDict short-circuits a null receiver");
        drop(helper);

        assert!(top_level.is_null());
        assert!(!is_different);
        assert!(pdf.get_warnings().is_empty());
    }

    #[test]
    fn form_node_step_checks_for_loops_only_from_depth_ten() {
        let mut seen = BTreeSet::new();
        let mut depth = 0;
        let node = ObjectHandle::new_indirect_unresolved(ObjectRef::new(10, 0), -1);
        // Repeats below depth ten are not recorded.
        for _ in 0..9 {
            assert!(super::form_node_step(&mut depth, &mut seen, &node, 100));
        }
        assert!(seen.is_empty());
        assert!(super::form_node_step(&mut depth, &mut seen, &node, 100));
        assert!(!super::form_node_step(&mut depth, &mut seen, &node, 100));

        // The depth limit stops a walk that never repeats, such as one
        // through direct dictionaries.
        let mut seen = BTreeSet::new();
        let mut depth = 0;
        let direct = ObjectHandle::dictionary(Vec::new());
        for _ in 0..3 {
            assert!(super::form_node_step(&mut depth, &mut seen, &direct, 3));
        }
        assert!(!super::form_node_step(&mut depth, &mut seen, &direct, 3));
    }

    #[test]
    fn direct_field_is_returned_as_the_top_level_handle() {
        let mut pdf = Pdf::empty().expect("empty PDF");
        let mut helper = super::FormFieldObjectHelper::from_object_handle(
            ObjectHandle::dictionary(Vec::new()),
            &mut pdf,
        );

        let (top_level, is_different) = helper
            .get_top_level_field()
            .expect("qpdf returns the direct top-level helper");
        assert!(top_level.object_ref().is_none());
        assert!(!is_different);
    }

    #[test]
    fn set_checkbox_value_syncs_as_for_a_direct_merged_field_widget() {
        // qpdf's `setCheckBoxValue` (`QPDFFormFieldObjectHelper.cc:416-462`)
        // operates on `this->oh` directly with no dependency on whether it
        // has an object number -- a checkbox where the field and widget are
        // merged into one direct dictionary (no /Kids, /AP on the field
        // itself) must still get /AS synced, not just /V.
        let mut pdf = Pdf::empty().expect("empty PDF");
        let field = ObjectHandle::dictionary(vec![
            (b"/FT".to_vec(), ObjectHandle::name(b"Btn".to_vec())),
            (
                b"/AP".to_vec(),
                ObjectHandle::dictionary(vec![(
                    b"/N".to_vec(),
                    ObjectHandle::dictionary(vec![
                        (b"/Off".to_vec(), ObjectHandle::null()),
                        (b"/Chosen".to_vec(), ObjectHandle::null()),
                    ]),
                )]),
            ),
        ]);
        let mut helper = super::FormFieldObjectHelper::from_object_handle(field.clone(), &mut pdf);
        helper
            .set_value(ObjectHandle::name(b"On".to_vec()))
            .expect("set direct merged checkbox value");

        assert_eq!(
            field.try_get_key(b"/V").unwrap().as_name(),
            Some(b"Chosen".to_vec())
        );
        assert_eq!(
            field.try_get_key(b"/AS").unwrap().as_name(),
            Some(b"Chosen".to_vec()),
            "a direct merged field/widget checkbox must have /AS synced, not just /V"
        );
    }

    #[test]
    fn broken_radio_button_set_value_records_qpdf_warning() {
        let mut pdf = Pdf::empty().expect("empty PDF");
        let field = pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(vec![
                (b"/FT".to_vec(), ObjectHandle::name(b"Btn".to_vec())),
                (b"/Ff".to_vec(), ObjectHandle::integer(1 << 15)),
                (
                    b"/Kids".to_vec(),
                    ObjectHandle::array(vec![ObjectHandle::dictionary(Vec::new())]),
                ),
            ]))
            .expect("allocate broken radio field");
        let field_ref = field.object_ref().expect("radio field reference");

        {
            let mut helper = super::FormFieldObjectHelper::new(field_ref, &mut pdf);
            helper
                .set_value(ObjectHandle::name(b"2".to_vec()))
                .expect("set broken radio value");
        }

        let diagnostics = pdf.repair_diagnostics();
        let messages: Vec<_> = diagnostics
            .entries()
            .iter()
            .map(|diagnostic| String::from_utf8_lossy(diagnostic.what_bytes()).into_owned())
            .collect();
        assert_eq!(
            messages,
            ["object 3 0: unable to set the value of this radio button"]
        );
    }

    #[test]
    fn broken_checkbox_set_value_records_qpdf_warning() {
        let mut pdf = Pdf::empty().expect("empty PDF");
        let field = pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(vec![(
                b"/FT".to_vec(),
                ObjectHandle::name(b"Btn".to_vec()),
            )]))
            .expect("allocate broken checkbox field");
        let field_ref = field.object_ref().expect("checkbox field reference");

        {
            let mut helper = super::FormFieldObjectHelper::new(field_ref, &mut pdf);
            helper
                .set_value(ObjectHandle::name(b"Sure".to_vec()))
                .expect("set broken checkbox value");
        }

        let diagnostics = pdf.repair_diagnostics();
        let messages: Vec<_> = diagnostics
            .entries()
            .iter()
            .map(|diagnostic| String::from_utf8_lossy(diagnostic.what_bytes()).into_owned())
            .collect();
        assert_eq!(
            messages,
            ["object 3 0: unable to set the value of this checkbox"]
        );
    }

    #[test]
    fn button_set_value_type_and_pushbutton_warnings_follow_qpdf() {
        let mut pdf = Pdf::open_mem_owned_with_options(
            include_bytes!("../../../tests/fixtures/minimal.pdf").to_vec(),
            crate::PdfOpenOptions {
                suppress_warnings: true,
                ..crate::PdfOpenOptions::default()
            },
        )
        .expect("open minimal PDF");
        let checkbox = pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(vec![(
                b"/FT".to_vec(),
                ObjectHandle::name(b"Btn".to_vec()),
            )]))
            .expect("allocate checkbox");
        let radio = pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(vec![
                (b"/FT".to_vec(), ObjectHandle::name(b"Btn".to_vec())),
                (b"/Ff".to_vec(), ObjectHandle::integer(1 << 15)),
            ]))
            .expect("allocate radio");
        let pushbutton = pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(vec![
                (b"/FT".to_vec(), ObjectHandle::name(b"Btn".to_vec())),
                (b"/Ff".to_vec(), ObjectHandle::integer(1 << 16)),
            ]))
            .expect("allocate pushbutton");

        {
            let mut helper = super::FormFieldObjectHelper::new(
                checkbox.object_ref().expect("checkbox reference"),
                &mut pdf,
            );
            helper
                .set_value(ObjectHandle::integer(1))
                .expect("set checkbox with invalid value type");
        }
        {
            let mut helper = super::FormFieldObjectHelper::new(
                radio.object_ref().expect("radio reference"),
                &mut pdf,
            );
            helper
                .set_value(ObjectHandle::integer(1))
                .expect("set radio with invalid value type");
        }
        {
            let mut helper = super::FormFieldObjectHelper::new(
                pushbutton.object_ref().expect("pushbutton reference"),
                &mut pdf,
            );
            helper
                .set_value(ObjectHandle::name(b"On".to_vec()))
                .expect("set pushbutton value");
        }

        let diagnostics = pdf.repair_diagnostics();
        let messages: Vec<_> = diagnostics
            .entries()
            .iter()
            .map(|diagnostic| diagnostic.message_string())
            .collect();
        assert!(messages.iter().any(|message| message.contains(
            "ignoring attempt to set a checkbox field to a value whose type is not name"
        )));
        assert!(messages.iter().any(|message| message.contains(
            "ignoring attempt to set a radio button field to an object that is not a name"
        )));
        assert!(messages.iter().any(
            |message| message.contains("ignoring attempt set the value of a pushbutton field")
        ));
    }

    #[test]
    fn radio_button_shape_failures_warn_once_per_missing_widget() {
        let mut pdf = Pdf::open_mem_owned_with_options(
            include_bytes!("../../../tests/fixtures/minimal.pdf").to_vec(),
            crate::PdfOpenOptions {
                suppress_warnings: true,
                ..crate::PdfOpenOptions::default()
            },
        )
        .expect("open minimal PDF");
        let field = pdf
            .make_indirect_object_handle(ObjectHandle::dictionary(vec![
                (b"/FT".to_vec(), ObjectHandle::name(b"Btn".to_vec())),
                (b"/Ff".to_vec(), ObjectHandle::integer(1 << 15)),
                (
                    b"/Kids".to_vec(),
                    ObjectHandle::array(vec![
                        ObjectHandle::integer(1),
                        ObjectHandle::dictionary(vec![(
                            b"/Kids".to_vec(),
                            ObjectHandle::array(Vec::new()),
                        )]),
                    ]),
                ),
            ]))
            .expect("allocate malformed radio field");

        {
            let mut helper = super::FormFieldObjectHelper::new(
                field.object_ref().expect("radio reference"),
                &mut pdf,
            );
            helper
                .set_value(ObjectHandle::name(b"On".to_vec()))
                .expect("set malformed radio value");
        }

        let diagnostics = pdf.repair_diagnostics();
        let messages: Vec<_> = diagnostics
            .entries()
            .iter()
            .map(|diagnostic| diagnostic.message_string())
            .filter(|message| message.contains("unable to set the value of this radio button"))
            .collect();
        assert_eq!(messages.len(), 2);
    }
}
