//! Appearance-stream generators for AcroForm widgets.
//!
//! qpdf correspondence: `QPDFFormFieldObjectHelper.cc` rendering primitives.
//!
//! This module builds the `/AP/N` (normal-appearance) Form XObject for
//! AcroForm **Tx** and **Ch** widgets. Button appearance generation is not
//! part of the production path: qpdf's
//! `QPDFFormFieldObjectHelper::generateAppearance` dispatches only `/Tx` and
//! `/Ch` (`QPDFFormFieldObjectHelper.cc:472-478`).
//! New streams install an independently built dictionary through
//! `ObjectHandle::replace_dict`, mirroring qpdf's `replaceDict`
//! (`QPDFFormFieldObjectHelper.cc:773-778`, `QPDF_Stream.cc:688-692`).
//!
//! The production route follows qpdf's limited generator rather than adding a
//! font-metrics layout engine: quadding is ignored, and text is encoded as
//! ASCII unless qpdf finds a `/Encoding /WinAnsiEncoding` or
//! `/MacRomanEncoding` font in the existing appearance resources or
//! document-level `/AcroForm /DR` (`QPDFFormFieldObjectHelper.cc:576-577,
//! 811-849`).

use std::io::{Read, Seek};
use std::rc::Rc;

use crate::annotation_object_helper::AnnotationObjectHelper;
use crate::content_stream::{
    parse_content_stream_handles_with_recoverable_warnings, ObjectHandleParserCallbacks,
    ParseControl,
};
use crate::default_appearance::parse_default_appearance;
use crate::form_field_object_helper::FormFieldObjectHelper;
use crate::object_handle::ObjectHandle;
use crate::pdf_syntax::write_string_value;
use crate::pipeline::PipelineResult;
use crate::token_filter::{TokenFilter, TokenFilterOutput};
use crate::tokenizer::{Token, TokenType};
use crate::{Error, ObjectRef, Pdf, Rectangle, Result};

/// Read a rectangle-shaped array (`/Rect`, `/BBox`, …) at `key` through a
/// live handle. qpdf's `QPDFObjectHandle::getArrayAsRectangle` accepts any
/// four numeric entries and normalizes the two corners with min/max before
/// returning the rectangle (`libqpdf/QPDFObjectHandle.cc:816-836`).
fn resolve_rectangle_canonical(handle: &ObjectHandle, key: &[u8]) -> Result<Option<Rectangle>> {
    let rect = handle.try_get_key(key)?;
    let Some(items) = rect.try_as_array()? else {
        return Ok(None);
    };
    if items.len() != 4 {
        return Ok(None);
    }

    let mut values = [0.0; 4];
    for (index, item) in items.into_iter().enumerate() {
        if !item.try_is_number()? {
            return Ok(None);
        }
        values[index] = item.try_get_numeric_value()?;
    }
    Ok(Some(Rectangle::new(
        values[0].min(values[2]),
        values[1].min(values[3]),
        values[0].max(values[2]),
        values[1].max(values[3]),
    )))
}

/// Read a widget rectangle through the live annotation handle.
fn resolve_rect_canonical(widget: &ObjectHandle) -> Result<Option<Rectangle>> {
    resolve_rectangle_canonical(widget, b"/Rect")
}

/// Resolve the bounding box used to size a widget's `/AP/N` appearance
/// content.
///
/// qpdf's `QPDFFormFieldObjectHelper::generateTextAppearance` only derives
/// the box from the widget's `/Rect` when creating a fresh `/AP/N` stream.
/// When `/AP/N` is *already* a stream, it lays out content against that
/// stream's own `/BBox` instead -- never against the current `/Rect` -- and
/// leaves `/BBox` itself completely untouched
/// (`libqpdf/QPDFFormFieldObjectHelper.cc:766-793`). If that existing
/// `/BBox` is not a valid four-number rectangle, qpdf warns and aborts
/// appearance generation entirely rather than falling back to `/Rect`
/// (`QPDFFormFieldObjectHelper.cc:788-791`).
/// A fresh stream's `/BBox` is `[0 0 rect_width rect_height]`, so the fallback
/// below returns that normalized coordinate system rather than the Widget's
/// absolute `/Rect` origin (`QPDFFormFieldObjectHelper.cc:778-782`).
///
/// Verified against a real `qpdf 11.9.0 --generate-appearances` run: a
/// widget with an existing `/AP/N` `/BBox [0 0 190 20]` and an enlarged
/// `/Rect [10 10 400 130]` is rewritten with `/BBox` still `[0 0 190 20]`,
/// and the appearance content's `Td` offsets are computed from that
/// unchanged 190×20 box.
fn resolve_appearance_bbox_canonical(widget: &ObjectHandle) -> Result<Option<Rectangle>> {
    let normal = resolve_normal_appearance_canonical(widget)?;
    normal.try_dereference()?;
    if let Some(stream_dict) = normal.as_stream_dict() {
        return resolve_rectangle_canonical(&stream_dict, b"/BBox");
    }
    let Some(rect) = resolve_rect_canonical(widget)? else {
        return Ok(None);
    };
    Ok(Some(Rectangle::new(
        0.0,
        0.0,
        rect.urx - rect.llx,
        rect.ury - rect.lly,
    )))
}

/// Select `/AP/N`, including qpdf's `/AS` lookup when `/N` is a state
/// dictionary. The annotation helper owns this qpdf responsibility.
fn resolve_normal_appearance_canonical(widget: &ObjectHandle) -> Result<ObjectHandle> {
    let mut annotation = AnnotationObjectHelper::new(widget.clone());
    annotation.get_appearance_stream(b"/N")
}

#[derive(Clone, Copy)]
enum AppearanceEncoding {
    Ascii,
    WinAnsi,
    MacRoman,
}

#[derive(Clone)]
struct AppearanceFont {
    font: ObjectHandle,
    encoding: AppearanceEncoding,
    from_default_resources: bool,
}

fn font_from_resources(
    resources: ObjectHandle,
    resource_name: &[u8],
) -> Result<Option<ObjectHandle>> {
    if !resources.try_is_dictionary()? {
        return Ok(None);
    }
    let font_dict = resources.try_get_key(b"/Font")?;
    if !font_dict.try_is_dictionary()? {
        return Ok(None);
    }
    let resource_key = {
        let mut key = Vec::with_capacity(resource_name.len() + 1);
        key.push(b'/');
        key.extend_from_slice(resource_name);
        key
    };
    // qpdf 12.4.4 reads the font through a `Dictionary` view, so a
    // non-dictionary entry counts as absent (`QPDFFormFieldObjectHelper.cc:1068`).
    let font = font_dict.try_get_key(&resource_key)?;
    Ok(font.try_is_dictionary()?.then_some(font))
}

fn appearance_font_encoding(font: &ObjectHandle) -> Result<AppearanceEncoding> {
    font.try_dereference()?;
    let encoding = font.try_get_key(b"/Encoding")?;
    Ok(match encoding.try_as_name()?.as_deref() {
        Some(b"WinAnsiEncoding") => AppearanceEncoding::WinAnsi,
        Some(b"MacRomanEncoding") => AppearanceEncoding::MacRoman,
        _ => AppearanceEncoding::Ascii,
    })
}

fn lookup_appearance_font<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    field: ObjectHandle,
    normal_appearance: &ObjectHandle,
    resource_name: Option<&[u8]>,
) -> Result<Option<AppearanceFont>> {
    let Some(resource_name) = resource_name.filter(|name| !name.is_empty()) else {
        return Ok(None);
    };

    normal_appearance.try_dereference()?;
    if let Some(stream_dict) = normal_appearance.as_stream_dict() {
        let resources = stream_dict.try_get_key(b"/Resources")?;
        if let Some(font) = font_from_resources(resources, resource_name)? {
            let encoding = appearance_font_encoding(&font)?;
            return Ok(Some(AppearanceFont {
                font,
                encoding,
                from_default_resources: false,
            }));
        }
    }

    let resources =
        FormFieldObjectHelper::from_object_handle(field, pdf).get_default_resources()?;
    let Some(resources) = resources else {
        return Ok(None);
    };
    let Some(font) = font_from_resources(resources, resource_name)? else {
        return Ok(None);
    };
    // qpdf merges a document-level fallback font only when the resolved
    // resource is a dictionary (`QPDFFormFieldObjectHelper.cc:817-832`).
    // A malformed scalar `/DR` entry is treated as no usable font rather
    // than being copied into the appearance resource dictionary.
    if !font.try_is_dictionary()? {
        return Ok(None);
    }
    let encoding = appearance_font_encoding(&font)?;
    Ok(Some(AppearanceFont {
        font,
        encoding,
        from_default_resources: true,
    }))
}

fn encode_appearance_text(value: &str, encoding: AppearanceEncoding) -> Vec<u8> {
    match encoding {
        AppearanceEncoding::Ascii => crate::qutil::utf8_to_ascii(value.as_bytes()),
        AppearanceEncoding::WinAnsi => crate::qutil::utf8_to_win_ansi(value.as_bytes()),
        AppearanceEncoding::MacRoman => crate::qutil::utf8_to_mac_roman(value.as_bytes()),
    }
}

#[derive(Clone, Copy)]
enum AppearanceFilterState {
    Top,
    Bmc,
    Emc,
    End,
}

/// qpdf's `ValueSetter` boundary for an existing `/AP/N` stream. The
/// generated appearance is stored as the replacement body only: the original
/// `/Tx BMC` prefix and any post-`EMC` tokens remain owned by the source
/// stream, exactly as `QPDFFormFieldObjectHelper.cc:524-570` does.
struct AppearanceTokenFilter {
    replacement_body: Vec<u8>,
    state: AppearanceFilterState,
    replaced: bool,
}

impl AppearanceTokenFilter {
    fn new(content: &[u8]) -> Self {
        const PREFIX: &[u8] = b"/Tx BMC\n";
        const SUFFIX: &[u8] = b"EMC\n";
        let replacement_body = content
            .strip_prefix(PREFIX)
            .and_then(|content| content.strip_suffix(SUFFIX))
            .unwrap_or(content)
            .to_vec();
        Self {
            replacement_body,
            state: AppearanceFilterState::Top,
            replaced: false,
        }
    }
}

impl TokenFilter for AppearanceTokenFilter {
    fn handle_token(
        &mut self,
        token: &Token,
        output: &mut TokenFilterOutput<'_>,
    ) -> PipelineResult<()> {
        let mut replace = false;
        match self.state {
            AppearanceFilterState::Top => {
                output.write_token(token)?;
                if token.is_word_value(b"BMC") {
                    self.state = AppearanceFilterState::Bmc;
                }
            }
            AppearanceFilterState::Bmc => {
                if matches!(token.token_type, TokenType::Space | TokenType::Comment) {
                    output.write_token(token)?;
                } else {
                    self.state = AppearanceFilterState::Emc;
                    if token.is_word_value(b"EMC") {
                        replace = true;
                        self.state = AppearanceFilterState::End;
                    }
                }
            }
            AppearanceFilterState::Emc => {
                if token.is_word_value(b"EMC") {
                    replace = true;
                    self.state = AppearanceFilterState::End;
                }
            }
            AppearanceFilterState::End => output.write_token(token)?,
        }
        if replace {
            self.replaced = true;
            output.write(&self.replacement_body)?;
            output.write(b"EMC")?;
        }
        Ok(())
    }

    fn handle_eof(&mut self, output: &mut TokenFilterOutput<'_>) -> PipelineResult<()> {
        if !self.replaced {
            output.write(b"/Tx BMC\n")?;
            output.write(&self.replacement_body)?;
            output.write(b"EMC")?;
            self.replaced = true;
        }
        Ok(())
    }
}

/// Build and install a new `/AP/N` Form XObject through canonical handles.
///
/// This is the qpdf `QPDFFormFieldObjectHelper::generateTextAppearance`
/// allocation boundary. New streams and font dictionaries are registered by
/// the document's canonical allocator; the widget and its existing `/AP`
/// dictionary are then mutated in place, preserving every handle identity
/// already held by the caller.
///
/// Returns `Ok(None)` when `/AP` is present but not a dictionary: qpdf's
/// `replaceKey` no-ops (with a warning) on a non-dictionary receiver
/// (`QPDFObjectHandle::replaceKey`, `QPDFObjectHandle.cc:1199-1210`), so the
/// freshly built stream is never linked into the widget's `/AP/N`. `None`
/// keeps that outcome visible to the caller instead of returning a stream
/// ref the widget does not actually reference.
fn resource_key(name: &[u8]) -> Vec<u8> {
    let mut key = Vec::with_capacity(name.len() + 1);
    key.push(b'/');
    key.extend_from_slice(name);
    key
}

/// Force the DA font into the appearance's own `/Resources /Font`, as qpdf
/// 12.4.4 does whenever the font is not already there
/// (`QPDFFormFieldObjectHelper.cc:1066-1080`): an indirect resource
/// dictionary is replaced by an indirect copy, an empty `/Font` is merged in,
/// and the font found in `/DR` (absent when `/DR` has none) is set under the
/// DA name.
fn merge_appearance_font<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    stream_dict: &ObjectHandle,
    resource_name: &[u8],
    font: Option<&ObjectHandle>,
) -> Result<()> {
    let resources = stream_dict.try_get_key(b"/Resources")?;
    if !resources.try_is_dictionary()? {
        return Ok(());
    }
    resources.try_dereference()?;
    let resources = if resources.is_indirect() {
        let copy = resources.shallow_copy()?;
        let indirect = pdf.make_indirect_object_handle(copy)?;
        stream_dict.replace_key(b"/Resources", indirect.clone())?;
        indirect
    } else {
        resources
    };
    let empty_font = ObjectHandle::dictionary(vec![(
        b"/Font".to_vec(),
        ObjectHandle::dictionary(Vec::new()),
    )]);
    resources.merge_resources(&empty_font)?;
    resources.try_get_key(b"/Font")?.replace_key(
        &resource_key(resource_name),
        font.cloned().unwrap_or_else(ObjectHandle::null),
    )?;
    Ok(())
}

/// Port of qpdf 12.4.4 `FormNode::generateTextAppearance`
/// (`QPDFFormFieldObjectHelper.cc:1002-1111`) from the point where the
/// appearance stream is chosen.
///
/// A widget without a normal appearance gets a fresh `/Tx BMC EMC` stream,
/// installed in the field's `/AP` dictionary when the field has one and
/// otherwise as a new widget `/AP`. The DA font is then forced into the
/// stream's resources, and the value is written eagerly: the stream's fully
/// decoded data runs through the value-setting token filter and replaces the
/// stream data, dropping `/Filter` and `/DecodeParms` and setting `/Length`.
#[allow(clippy::too_many_arguments)]
fn install_normal_appearance_canonical_handles<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    field: &ObjectHandle,
    widget: ObjectHandle,
    content: Vec<u8>,
    bbox_w: f64,
    bbox_h: f64,
    da_font_name: Option<&[u8]>,
    font_resource: Option<AppearanceFont>,
) -> Result<Option<ObjectRef>> {
    widget.try_dereference()?;
    let mut normal = resolve_normal_appearance_canonical(&widget)?;
    normal.try_dereference()?;

    if normal.as_stream_dict().is_none() {
        let stream = pdf.new_stream_with_data(Rc::new(b"/Tx BMC\nEMC\n".to_vec()))?;
        let bbox = ObjectHandle::array(vec![
            ObjectHandle::real(0.0),
            ObjectHandle::real(0.0),
            ObjectHandle::real(bbox_w),
            ObjectHandle::real(bbox_h),
        ]);
        let resources = ObjectHandle::dictionary(vec![(
            b"/ProcSet".to_vec(),
            ObjectHandle::array(vec![
                ObjectHandle::name(b"PDF".to_vec()),
                ObjectHandle::name(b"Text".to_vec()),
            ]),
        )]);
        stream.replace_dict(ObjectHandle::dictionary(vec![
            (b"/BBox".to_vec(), bbox),
            (b"/Resources".to_vec(), resources),
            (b"/Subtype".to_vec(), ObjectHandle::name(b"Form".to_vec())),
            (b"/Type".to_vec(), ObjectHandle::name(b"XObject".to_vec())),
        ]))?;
        field.try_dereference()?;
        let field_ap = field.try_get_key(b"/AP")?;
        if field_ap.try_is_dictionary()? {
            field_ap.replace_key(b"/N", stream.clone())?;
        } else {
            widget.replace_key(
                b"/AP",
                ObjectHandle::dictionary(vec![(b"/N".to_vec(), stream.clone())]),
            )?;
        }
        normal = stream;
    }

    let stream_dict = normal
        .as_stream_dict()
        .expect("the normal appearance is a stream here");
    if let Some(resource_name) = da_font_name.filter(|name| !name.is_empty()) {
        let in_own_resources = font_resource
            .as_ref()
            .is_some_and(|font| !font.from_default_resources);
        if !in_own_resources {
            merge_appearance_font(
                pdf,
                &stream_dict,
                resource_name,
                font_resource.as_ref().map(|font| &font.font),
            )?;
        }
    }

    let data = normal.get_stream_data(crate::writer::DecodeLevel::All)?;
    let mut output = crate::pipeline::Buffer::new("appearance value", None);
    {
        let mut filter = AppearanceTokenFilter::new(&content);
        let mut tokenizer = crate::pipeline::QpdfTokenizer::new("", &mut filter, Some(&mut output));
        crate::pipeline::Pipeline::write(&mut tokenizer, &data)?;
        crate::pipeline::Pipeline::finish(&mut tokenizer)?;
    }
    let result = output.get_buffer()?.to_vec();
    normal.replace_stream_data(
        Rc::new(result),
        Some(ObjectHandle::null()),
        Some(ObjectHandle::null()),
    )?;

    // cov:ignore-start: new_stream_with_data always allocates an indirect stream
    let stream_ref = normal.object_ref().ok_or_else(|| {
        Error::Unsupported("normal appearance stream is not indirect".to_string())
    })?;
    // cov:ignore-end
    Ok(Some(stream_ref))
}

/// Canonical Tx appearance generation. Graph reads and writes stay on the
/// field/widget handles; only the appearance content itself is a byte buffer.
#[cfg(test)]
pub(crate) fn render_text_field_canonical<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    field_ref: ObjectRef,
    widget_ref: ObjectRef,
) -> Result<Option<ObjectRef>> {
    let field = pdf.get_object_handle(field_ref);
    let widget = pdf.get_object_handle(widget_ref);
    render_text_field_canonical_handles(pdf, field, widget)
}

/// Canonical Tx appearance generation from live field and Widget handles.
pub(crate) fn render_text_field_canonical_handles<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    field: ObjectHandle,
    widget: ObjectHandle,
) -> Result<Option<ObjectRef>> {
    let field_type =
        FormFieldObjectHelper::from_object_handle(field.clone(), pdf).get_field_type()?;
    if field_type.as_deref() != Some(b"/Tx") {
        return Ok(None);
    }

    let value =
        FormFieldObjectHelper::from_object_handle(field.clone(), pdf).get_value_as_string()?;
    widget.try_dereference()?;
    let Some(rect) = resolve_appearance_bbox_canonical(&widget)? else {
        return Ok(None);
    };
    let bbox_w = rect.urx - rect.llx;
    let bbox_h = rect.ury - rect.lly;
    // qpdf's QPDFObjectHandle::isRectangle validates only that all four
    // entries are numbers (`QPDFObjectHandle.cc:788-800`). It does not impose
    // a positive or minimum width/height before generateTextAppearance builds
    // the appearance from the rectangle (`QPDFFormFieldObjectHelper.cc:766-851`).
    if !bbox_w.is_finite() || !bbox_h.is_finite() {
        return Ok(None);
    }

    let mut helper = FormFieldObjectHelper::from_object_handle(field.clone(), pdf);
    let default_appearance = helper.get_default_appearance()?;
    let da = parse_default_appearance(default_appearance.as_bytes());
    drop(helper);

    let normal_appearance = resolve_normal_appearance_canonical(&widget)?;
    let font = lookup_appearance_font(
        pdf,
        field.clone(),
        &normal_appearance,
        da.font_name.as_deref(),
    )?; // cov:ignore: lookup error propagation is covered by the qpdf-shaped helper tests
    let encoding = font
        .as_ref()
        .map(|font| font.encoding)
        .unwrap_or(AppearanceEncoding::Ascii);
    // qpdf's ValueSetter ignores quadding and uses 11pt when the /DA Tf
    // operand is absent or auto-sized (`QPDFFormFieldObjectHelper.cc:797-860`).
    let font_size = if da.auto_size { 11.0 } else { da.font_size };
    let content = build_qpdf_choice_appearance_content(
        default_appearance.as_bytes(),
        &encode_appearance_text(&value, encoding),
        &[],
        rect,
        font_size,
        true,
    );
    install_normal_appearance_canonical_handles(
        pdf,
        &field,
        widget,
        content,
        bbox_w,
        bbox_h,
        da.font_name.as_deref(),
        font,
    )
}

/// Canonical Ch appearance generation from live field and Widget handles.
pub(crate) fn render_choice_field_canonical_handles<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    field: ObjectHandle,
    widget: ObjectHandle,
) -> Result<Option<ObjectRef>> {
    let field_type =
        FormFieldObjectHelper::from_object_handle(field.clone(), pdf).get_field_type()?;
    if field_type.as_deref() != Some(b"/Ch") {
        return Ok(None);
    }

    widget.try_dereference()?;
    let Some(rect) = resolve_appearance_bbox_canonical(&widget)? else {
        return Ok(None);
    };
    let bbox_w = rect.urx - rect.llx;
    let bbox_h = rect.ury - rect.lly;
    // Keep qpdf's numeric-rectangle contract: a finite subunit or zero-sized
    // rectangle still reaches the ValueSetter/content builder.
    if !bbox_w.is_finite() || !bbox_h.is_finite() {
        return Ok(None);
    }

    let mut helper = FormFieldObjectHelper::from_object_handle(field.clone(), pdf);
    let default_appearance = helper.get_default_appearance()?;
    let da = parse_default_appearance(default_appearance.as_bytes());
    // qpdf's `getFlags()` returns a signed C++ `int` and tests the combo
    // bit directly on that signed value (`getFlags() & ff_ch_combo`,
    // `QPDFFormFieldObjectHelper.cc:231-234,800`): for `/Ff -1`, all bits
    // are set in two's complement, so the combo bit reads as set. Do not
    // route through `u32::try_from`, which fails (and previously defaulted
    // to zero) for any negative `/Ff`, incorrectly clearing the combo bit.
    //
    // qpdf's `getFlags()` reads `/Ff` through
    // `QPDFObjectHandle::getIntValueAsInt` (`QPDFObjectHandle.cc:525-540`),
    // which *saturates* an out-of-`int`-range value to `INT_MIN`/`INT_MAX`
    // rather than passing its bit pattern through -- so it is the
    // saturated 32-bit value, not the raw stored integer, that qpdf masks
    // against `ff_ch_combo`. Clamp to the `i32` range before masking so an
    // out-of-range `/Ff` (e.g. `4294967296`, which saturates to `INT_MAX`
    // and so has the combo bit set) agrees with qpdf instead of testing a
    // bit pattern qpdf never actually forms.
    let flags = helper
        .field_flags()?
        .unwrap_or(0)
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX));
    let value = helper.get_value_as_string()?;
    let options = helper.get_choices()?;
    drop(helper);

    let normal_appearance = resolve_normal_appearance_canonical(&widget)?;
    let font = lookup_appearance_font(
        pdf,
        field.clone(),
        &normal_appearance,
        da.font_name.as_deref(),
    )?; // cov:ignore: lookup error propagation is covered by the qpdf-shaped helper tests
    let encoding = font
        .as_ref()
        .map(|font| font.encoding)
        .unwrap_or(AppearanceEncoding::Ascii);
    // qpdf's ValueSetter starts from the Tf operand in /DA. A missing or
    // auto-sized Tf uses its source default of 11pt; it does not invent a
    // field-height-dependent size here.
    let font_size = if da.auto_size { 11.0 } else { da.font_size };
    let content = build_qpdf_choice_appearance_content(
        default_appearance.as_bytes(),
        &encode_appearance_text(&value, encoding),
        &options
            .iter()
            .map(|option| encode_appearance_text(option, encoding))
            .collect::<Vec<_>>(),
        rect,
        font_size,
        flags & 0x20000 != 0,
    );
    install_normal_appearance_canonical_handles(
        pdf,
        &field,
        widget,
        content,
        bbox_w,
        bbox_h,
        da.font_name.as_deref(),
        font,
    )
}

/// Canonical Ch appearance generation. Graph reads and writes stay on the
/// field/widget handles; only the appearance content itself is a byte buffer.
#[cfg(test)]
pub(crate) fn render_choice_field_canonical<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    field_ref: ObjectRef,
    widget_ref: ObjectRef,
) -> Result<Option<ObjectRef>> {
    let field = pdf.get_object_handle(field_ref);
    let widget = pdf.get_object_handle(widget_ref);
    render_choice_field_canonical_handles(pdf, field, widget)
}

/// Substitute `/DA`'s `Tf` size operand with `resolved_font_size` when it
/// differs from the parsed literal by more than qpdf's `0.001` tolerance,
/// mirroring `TfFinder::getDA()` (`QPDFFormFieldObjectHelper.cc:729-746`).
///
/// Returns `default_appearance` unchanged when no numeric token precedes a
/// `Tf` operator. qpdf's `TfFinder` records the last numeric token globally,
/// rather than requiring a valid `<name> <size>` operand pair, and replaces only
/// the numeric token belonging to the last `Tf` (`QPDFFormFieldObjectHelper.cc:
/// 667-745`). Preserve that token-level recovery for malformed/default-size
/// appearances such as `0 Tf 0 g`, where qpdf substitutes its 11pt fallback.
fn substitute_da_tf_operand(default_appearance: &[u8], resolved_font_size: f64) -> Vec<u8> {
    struct TfOperandFinder {
        last_number: Option<(usize, usize, f64)>,
        tf_size_span: Option<(usize, usize, f64)>,
    }

    impl ObjectHandleParserCallbacks for TfOperandFinder {
        fn handle_object(
            &mut self,
            object: ObjectHandle,
            offset: usize,
            length: usize,
        ) -> Result<ParseControl> {
            if let Some(value) = object
                .as_real()
                .or_else(|| object.as_integer().map(|number| number as f64))
            {
                // qpdf's TfFinder keeps this number across every token and
                // operator; it does not clear the candidate at `rg`, `g`, or
                // another malformed operator boundary.
                self.last_number = Some((offset, length, value));
            } else if object
                .as_operator()
                .is_some_and(|operator| operator.as_slice() == b"Tf")
            {
                self.tf_size_span = self.last_number;
            }
            Ok(ParseControl::Continue)
        }

        fn handle_eof(&mut self) -> Result<()> {
            Ok(())
        }
    }

    let mut finder = TfOperandFinder {
        last_number: None,
        tf_size_span: None,
    };
    // qpdf's `TfFinder` is a token filter fed by `Pl_QPDFTokenizer`
    // (`QPDFFormFieldObjectHelper.cc:804-810`): a bad token passes through as
    // raw text and never stops the scan, so a later `Tf` is still found. Use
    // the warning-and-continue context; a structural error partway through
    // still leaves whatever valid Tf occurrence was already found in place.
    let _ =
        parse_content_stream_handles_with_recoverable_warnings(default_appearance, "", &mut finder);

    let Some((offset, length, raw_value)) = finder.tf_size_span else {
        return default_appearance.to_vec();
    };
    if (raw_value - resolved_font_size).abs() <= 0.001 {
        return default_appearance.to_vec();
    }

    let mut out = Vec::with_capacity(default_appearance.len());
    out.extend_from_slice(&default_appearance[..offset]);
    out.extend_from_slice(fmt_f64(resolved_font_size).as_bytes());
    out.extend_from_slice(&default_appearance[offset + length..]);
    out
}

/// Reproduce qpdf 11.9.0's `ValueSetter::writeAppearance` layout. In
/// particular, `/I` and `/TI` are intentionally not consulted: the qpdf
/// implementation reads only `/V` and (for non-combo fields) `/Opt` before
/// selecting the visible rows (`QPDFFormFieldObjectHelper.cc:797-860`).
fn build_qpdf_choice_appearance_content(
    default_appearance: &[u8],
    value: &[u8],
    options: &[Vec<u8>],
    bbox: Rectangle,
    font_size: f64,
    is_combo: bool,
) -> Vec<u8> {
    let tfh = 1.2 * font_size;
    let bbox_w = bbox.urx - bbox.llx;
    let bbox_h = bbox.ury - bbox.lly;
    // `bbox_h` and `font_size` are attacker-controlled (`/Rect`, `/DA`): for
    // a small font_size and/or a huge bbox_h, `bbox_h / tfh` can exceed
    // `usize::MAX` as an f64, and `as usize` saturates rather than
    // overflowing (Rust's documented float-to-int cast behavior since
    // 1.45). Clamping immediately — before any signed arithmetic or
    // slicing — removes that saturation risk entirely. The bound is
    // `options.len() + 1`, not `options.len()`: the *found* branch below
    // replaces `lines` outright with a slice of `options` (needs at most
    // `options.len()` rows, and the fixup loop converges to the same
    // window for any max_rows at or above that), but the *not-found*
    // branch keeps the unmatched value as its own row and appends up to
    // `max_rows - 1` options on top, so it needs room for the value plus
    // every option -- `options.len() + 1` rows -- when the bounding box is
    // tall enough to hold them (the clamp in this function under-served
    // this branch by exactly one row).
    let max_rows = ((bbox_h / tfh).max(0.0) as usize).min(options.len().saturating_add(1));
    let mut lines = vec![value.to_vec()];
    let mut highlight = false;
    let mut highlight_index = 0usize;

    if !is_combo && !options.is_empty() && max_rows >= 2 {
        if let Some(found_index) = options.iter().position(|option| option == value) {
            // All-`usize` window arithmetic (no `as isize` bit
            // reinterpretation): `max_rows >= 2` here, so `first + max_rows
            // - 1` cannot underflow, and the fixup loop only decrements
            // `last` while it is still `>= options.len() >= 1`, so it can
            // never underflow past 0 either.
            let mut first = found_index.saturating_sub(1);
            let mut last = first + max_rows - 1;
            while last >= options.len() {
                first = first.saturating_sub(1);
                last -= 1;
            }
            highlight = true;
            highlight_index = found_index - first;
            lines = options[first..=last].to_vec();
        } else {
            highlight = true;
            lines.extend(options.iter().take(max_rows - 1).cloned());
        }
    }

    let mut out = Vec::new();
    out.extend_from_slice(b"/Tx BMC\n");
    let line_count = lines.len() as f64;
    // Keep qpdf's absolute coordinate system for existing appearance streams:
    // `ValueSetter` centers against `/BBox`'s `ury` and `lly`, then adds `lly`
    // to the rectangle/text placement (`QPDFFormFieldObjectHelper.cc:623-647`).
    let mut y = bbox.ury - ((bbox_h - (line_count * tfh)) / 2.0);
    if highlight {
        out.extend_from_slice(b"q\n0.85 0.85 0.85 rg\n");
        out.extend_from_slice(fmt_f64(bbox.llx).as_bytes());
        out.push(b' ');
        out.extend_from_slice(
            fmt_f64(bbox.lly + y - tfh * (highlight_index as f64 + 1.0)).as_bytes(),
        );
        out.push(b' ');
        out.extend_from_slice(fmt_f64(bbox_w).as_bytes());
        out.push(b' ');
        out.extend_from_slice(fmt_f64(tfh).as_bytes());
        out.extend_from_slice(b" re f\nQ\n");
    }
    y -= font_size;
    out.extend_from_slice(b"q\nBT\n");
    out.extend_from_slice(&substitute_da_tf_operand(default_appearance, font_size));
    out.push(b'\n');
    for (index, line) in lines.iter().enumerate() {
        if index == 0 {
            out.extend_from_slice(fmt_f64(bbox.llx + 1.0).as_bytes());
            out.push(b' ');
            out.extend_from_slice(fmt_f64(bbox.lly + y).as_bytes());
            out.extend_from_slice(b" Td\n");
        } else {
            out.extend_from_slice(b"0 ");
            out.extend_from_slice(fmt_f64(-tfh).as_bytes());
            out.extend_from_slice(b" Td\n");
        }
        // qpdf writes each generated value with `QPDF_String::unparse`, which
        // selects literal or hexadecimal syntax from the encoded bytes. This
        // matters for a single-byte value such as PDFDocEncoding 0xf7:
        // `10\xf7` becomes `<3130f7>`, not a UTF-8 lossy literal.
        crate::writer::output::with_buffer_sink(&mut out, |sink| write_string_value(sink, line))
            .expect("writing a PDF string to a Vec cannot fail");
        out.extend_from_slice(b" Tj\n");
    }
    out.extend_from_slice(b"ET\nQ\nEMC\n");
    out
}

/// Format an f64 for use in a PDF content stream (locale-independent).
fn fmt_f64(value: f64) -> String {
    if !value.is_finite() {
        return "0".to_string();
    }
    let formatted = format!("{value:.4}");
    let formatted = formatted.trim_end_matches('0');
    let formatted = formatted.trim_end_matches('.');
    if formatted.is_empty() || formatted == "-" {
        "0".to_string() // cov:ignore: fixed four-decimal formatting cannot produce an empty string or lone minus
    } else {
        formatted.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::{buffer::Buffer, qpdf_tokenizer::QpdfTokenizer, Pipeline};
    use std::io::Cursor;

    fn run_appearance_filter(source: &[u8], replacement: &[u8]) -> Vec<u8> {
        let mut filter = AppearanceTokenFilter::new(replacement);
        let mut sink = Buffer::new("appearance filter test", None);
        let mut tokenizer =
            QpdfTokenizer::new("appearance filter test", &mut filter, Some(&mut sink));
        tokenizer.write(source).expect("tokenizer write");
        tokenizer.finish().expect("tokenizer finish");
        drop(tokenizer);
        sink.get_buffer().expect("appearance filter output")
    }

    fn pdf_with_objects(objects: &[String]) -> Vec<u8> {
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::with_capacity(objects.len());
        for (index, object) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, object).as_bytes());
        }
        let xref_start = pdf.len();
        pdf.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_start}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        pdf
    }

    fn minimal_tx_pdf() -> Vec<u8> {
        pdf_with_objects(&[
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /DR <<>> /DA (/Helv 12 Tf 0 g) >> >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>".to_string(),
            "<< /Type /Annot /Subtype /Widget /FT /Tx /V (Hello) /Rect [10 10 200 30] >>".to_string(),
        ])
    }

    fn reversed_rect_tx_pdf() -> Vec<u8> {
        pdf_with_objects(&[
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /DR <<>> /DA (/Helv 12 Tf 0 g) >> >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>".to_string(),
            "<< /Type /Annot /Subtype /Widget /FT /Tx /V (Hello) /Rect [250 150 50 50] >>".to_string(),
        ])
    }

    fn existing_ap_with_bbox_pdf(field: &str, da: &str, bbox: &str, rect: &str) -> Vec<u8> {
        pdf_with_objects(&[
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /DR <<>> /DA (/Helv 10 Tf 0 g) >> >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>".to_string(),
            format!(
                "<< /Type /Annot /Subtype /Widget /FT {field} /V (B) /Opt [(A) (B) (C) (D)] /DA {da} /Rect {rect} /AP << /N 5 0 R >> >>"
            ),
            format!("<< /Type /XObject /Subtype /Form /BBox {bbox} /Resources <<>> /Length 4 >>\nstream\nq Q\nendstream"),
        ])
    }

    fn tx_without_rect_pdf() -> Vec<u8> {
        pdf_with_objects(&[
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /DR <<>> /DA (/Helv 12 Tf 0 g) >> >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>".to_string(),
            "<< /Type /Annot /Subtype /Widget /FT /Tx /V (Hello) >>".to_string(),
        ])
    }

    fn dr_font_tx_pdf(encoding: Option<&str>, value: &str) -> Vec<u8> {
        let font_encoding = encoding
            .map(|name| format!(" /Encoding /{name}"))
            .unwrap_or_default();
        pdf_with_objects(&[
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /DR << /Font << /F1 5 0 R >> >> /DA (/F1 12 Tf 0 g) >> >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>".to_string(),
            format!("<< /Type /Annot /Subtype /Widget /FT /Tx /V {value} /Rect [10 10 200 30] >>"),
            format!("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica{font_encoding} >>"),
        ])
    }

    fn malformed_dr_font_tx_pdf() -> Vec<u8> {
        pdf_with_objects(&[
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /DR << /Font << /F1 5 0 R >> >> /DA (/F1 12 Tf 0 g) >> >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>".to_string(),
            "<< /Type /Annot /Subtype /Widget /FT /Tx /V (Hello) /Rect [10 10 200 30] >>".to_string(),
            "42".to_string(),
        ])
    }

    fn generated_stream<R: Read + Seek>(pdf: &mut Pdf<R>, reference: ObjectRef) -> ObjectHandle {
        let stream = pdf.get_object_handle(reference);
        stream.try_is_scalar().expect("resolve appearance");
        stream
    }

    fn generated_stream_data<R: Read + Seek>(pdf: &mut Pdf<R>, reference: ObjectRef) -> Vec<u8> {
        generated_stream(pdf, reference)
            .get_stream_data(crate::DecodeLevel::Generalized)
            .expect("read generated appearance")
            .to_vec()
    }

    fn existing_ap_with_dr_font_pdf(resources_indirect: bool) -> Vec<u8> {
        let resources = if resources_indirect { "7 0 R" } else { "<<>>" };
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /DR << /Font << /F1 6 0 R >> >> /DA (/F1 12 Tf 0 g) >> >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>".to_string(),
            "<< /Type /Annot /Subtype /Widget /FT /Tx /V (Hello) /Rect [10 10 200 30] /AP << /N 5 0 R >> >>".to_string(),
            format!("<< /Type /XObject /Subtype /Form /BBox [0 0 190 20] /Resources {resources} /Length 4 >>\nstream\nq Q\nendstream"),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
        ];
        if resources_indirect {
            objects.push("<<>>".to_string());
        }
        pdf_with_objects(&objects)
    }

    fn replace_bytes_once(input: &mut Vec<u8>, from: &[u8], to: &[u8]) {
        let start = input
            .windows(from.len())
            .position(|window| window == from)
            .expect("fixture replacement must be present");
        input.splice(start..start + from.len(), to.iter().copied());
    }

    #[test]
    fn canonical_tx_adds_a_dr_font_to_direct_and_indirect_existing_resources() {
        for resources_indirect in [false, true] {
            let mut pdf = Pdf::open(Cursor::new(existing_ap_with_dr_font_pdf(
                resources_indirect,
            )))
            .expect("parse existing AP");
            let reference =
                render_text_field_canonical(&mut pdf, ObjectRef::new(4, 0), ObjectRef::new(4, 0))
                    .expect("generate")
                    .expect("Tx handled");
            assert_eq!(reference, ObjectRef::new(5, 0));
            let stream = generated_stream(&mut pdf, reference);
            let resources = stream
                .as_stream_dict()
                .expect("stream dictionary")
                .try_get_key(b"/Resources")
                .unwrap();
            resources.try_is_scalar().expect("resolve resources");
            let fonts = resources.try_get_key(b"/Font").unwrap();
            fonts.try_is_scalar().expect("resolve fonts");
            assert_eq!(
                fonts.try_get_key(b"/F1").unwrap().object_ref(),
                Some(ObjectRef::new(6, 0))
            );
        }
    }

    #[test]
    fn canonical_tx_leaves_existing_appearance_without_resources_unchanged() {
        let mut raw = existing_ap_with_dr_font_pdf(false);
        replace_bytes_once(&mut raw, b"/Resources <<>> ", b"");
        let mut pdf = Pdf::open(Cursor::new(raw)).expect("parse missing resources");
        let reference =
            render_text_field_canonical(&mut pdf, ObjectRef::new(4, 0), ObjectRef::new(4, 0))
                .expect("generate")
                .expect("Tx handled");
        assert_eq!(reference, ObjectRef::new(5, 0));
    }

    #[test]
    fn canonical_tx_uses_a_local_winansi_appearance_font() {
        let raw = pdf_with_objects(&[
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /DR <<>> /DA (/Helv 12 Tf 0 g) >> >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>".to_string(),
            "<< /Type /Annot /Subtype /Widget /FT /Tx /V (Hello) /DA (/F1 12 Tf 0 g) /Rect [10 10 200 30] /AP << /N 5 0 R >> >>".to_string(),
            "<< /Type /XObject /Subtype /Form /BBox [0 0 190 20] /Resources << /Font << /F1 6 0 R >> >> /Length 4 >>\nstream\nq Q\nendstream".to_string(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
        ]);
        let mut pdf = Pdf::open(Cursor::new(raw)).expect("parse local AP resource");
        let reference =
            render_text_field_canonical(&mut pdf, ObjectRef::new(4, 0), ObjectRef::new(4, 0))
                .expect("generate")
                .expect("Tx handled");
        assert_eq!(reference, ObjectRef::new(5, 0));
    }

    #[test]
    fn canonical_choice_uses_the_same_resource_lookup_boundary() {
        let raw = pdf_with_objects(&[
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /DR <<>> /DA (/Helv 12 Tf 0 g) >> >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>".to_string(),
            "<< /Type /Annot /Subtype /Widget /FT /Ch /V (Beta) /Opt [(Alpha) (Beta)] /DA (/Helv 10 Tf 0 g) /Rect [10 10 200 30] >>".to_string(),
        ]);
        let mut pdf = Pdf::open(Cursor::new(raw)).expect("parse choice");
        assert!(render_choice_field_canonical(
            &mut pdf,
            ObjectRef::new(4, 0),
            ObjectRef::new(4, 0)
        )
        .expect("generate choice")
        .is_some());
    }

    #[test]
    fn appearance_token_filter_matches_qpdf_value_setter_boundary() {
        let replacement = b"/Tx BMC\nreplacement\nEMC\n";
        assert_eq!(
            run_appearance_filter(b"/Tx BMC %old\n EMC q", replacement),
            b"/Tx BMC %old\n replacement\nEMC q"
        );
        assert_eq!(
            run_appearance_filter(b"q", replacement),
            b"q/Tx BMC\nreplacement\nEMC"
        );
    }

    #[test]
    fn canonical_tx_without_dr_has_procset_only_and_no_form_type() {
        let mut pdf = Pdf::open(Cursor::new(minimal_tx_pdf())).expect("parse");
        let reference =
            render_text_field_canonical(&mut pdf, ObjectRef::new(4, 0), ObjectRef::new(4, 0))
                .expect("generate")
                .expect("Tx handled");
        let stream = generated_stream(&mut pdf, reference);
        let dict = stream.as_stream_dict().expect("stream dictionary");
        let resources = dict.try_get_key(b"/Resources").unwrap();
        resources.try_is_scalar().expect("resolve resources");
        // qpdf 12.4.4 always merges the DA font's /Font dictionary; with no
        // /DR font it stays empty.
        let fonts = resources.try_get_key(b"/Font").unwrap();
        assert_eq!(
            fonts.try_as_dictionary().unwrap().map(|d| d.is_empty()),
            Some(true)
        );
        assert!(dict.try_get_key(b"/FormType").unwrap().is_null());
    }

    #[test]
    fn canonical_tx_reuses_dr_font_resource() {
        let mut pdf = Pdf::open(Cursor::new(dr_font_tx_pdf(None, "(Hello)"))).expect("parse");
        let reference =
            render_text_field_canonical(&mut pdf, ObjectRef::new(4, 0), ObjectRef::new(4, 0))
                .expect("generate")
                .expect("Tx handled");
        assert_eq!(reference, ObjectRef::new(6, 0));
        let stream = generated_stream(&mut pdf, reference);
        let resources = stream
            .as_stream_dict()
            .expect("stream dictionary")
            .try_get_key(b"/Resources")
            .unwrap();
        resources.try_is_scalar().expect("resolve resources");
        let fonts = resources.try_get_key(b"/Font").unwrap();
        fonts.try_is_scalar().expect("resolve fonts");
        assert_eq!(
            fonts.try_get_key(b"/F1").unwrap().object_ref(),
            Some(ObjectRef::new(5, 0))
        );
    }

    #[test]
    fn canonical_tx_ignores_a_non_dictionary_dr_font_resource() {
        let mut pdf = Pdf::open(Cursor::new(malformed_dr_font_tx_pdf())).expect("parse");
        let reference =
            render_text_field_canonical(&mut pdf, ObjectRef::new(4, 0), ObjectRef::new(4, 0))
                .expect("generate")
                .expect("Tx handled");
        let stream = generated_stream(&mut pdf, reference);
        let resources = stream
            .as_stream_dict()
            .expect("stream dictionary")
            .try_get_key(b"/Resources")
            .unwrap();
        resources.try_is_scalar().expect("resolve resources");
        let fonts = resources.try_get_key(b"/Font").unwrap();
        assert_eq!(
            fonts.try_as_dictionary().unwrap().map(|d| d.is_empty()),
            Some(true)
        );
    }

    #[test]
    fn canonical_tx_reuses_the_state_selected_stream() {
        let mut pdf = Pdf::open(Cursor::new(state_appearance_pdf())).expect("parse state AP");
        let reference =
            render_text_field_canonical(&mut pdf, ObjectRef::new(4, 0), ObjectRef::new(4, 0))
                .expect("generate")
                .expect("Tx handled");
        assert_eq!(reference, ObjectRef::new(5, 0));
    }

    #[test]
    fn canonical_tx_without_rect_skips_appearance_generation() {
        let mut pdf = Pdf::open(Cursor::new(tx_without_rect_pdf())).expect("parse missing Rect");
        assert!(
            render_text_field_canonical(&mut pdf, ObjectRef::new(4, 0), ObjectRef::new(4, 0))
                .expect("generation with missing Rect")
                .is_none()
        );
    }

    #[test]
    fn canonical_tx_normalizes_reversed_fresh_rect_like_qpdf() {
        let mut pdf = Pdf::open(Cursor::new(reversed_rect_tx_pdf())).expect("parse reversed Rect");
        let reference =
            render_text_field_canonical(&mut pdf, ObjectRef::new(4, 0), ObjectRef::new(4, 0))
                .expect("generate")
                .expect("Tx handled");
        let data = generated_stream_data(&mut pdf, reference);
        assert!(
            data.windows(b"1 45.2 Td".len())
                .any(|window| window == b"1 45.2 Td"),
            "qpdf normalizes reversed /Rect before fresh appearance sizing"
        );
    }

    #[test]
    fn canonical_tx_normalizes_reversed_existing_bbox_like_qpdf() {
        let mut pdf = Pdf::open(Cursor::new(existing_ap_with_bbox_pdf(
            "/Tx",
            "(/Helv 12 Tf 0 g)",
            "[0 100 200 0]",
            "[10 10 200 30]",
        )))
        .expect("parse reversed BBox");
        let reference =
            render_text_field_canonical(&mut pdf, ObjectRef::new(4, 0), ObjectRef::new(4, 0))
                .expect("generate")
                .expect("Tx handled");
        let data = generated_stream_data(&mut pdf, reference);
        assert!(
            data.windows(b"1 45.2 Td".len())
                .any(|window| window == b"1 45.2 Td"),
            "qpdf normalizes reversed /BBox before appearance layout"
        );
    }

    #[test]
    fn canonical_choice_normalizes_reversed_bbox_for_rows_and_highlight_like_qpdf() {
        let mut pdf = Pdf::open(Cursor::new(existing_ap_with_bbox_pdf(
            "/Ch",
            "(/Helv 10 Tf 0 g)",
            "[0 100 200 0]",
            "[10 10 200 110]",
        )))
        .expect("parse reversed choice BBox");
        let reference =
            render_choice_field_canonical(&mut pdf, ObjectRef::new(4, 0), ObjectRef::new(4, 0))
                .expect("generate")
                .expect("choice handled");
        let data = generated_stream_data(&mut pdf, reference);
        for value in [b"(A) Tj".as_slice(), b"(B) Tj", b"(C) Tj", b"(D) Tj"] {
            assert!(
                data.windows(value.len()).any(|window| window == value),
                "qpdf lays out all four rows for normalized choice /BBox"
            );
        }
        assert!(
            data.windows(b"0.85 0.85 0.85 rg".len())
                .any(|window| window == b"0.85 0.85 0.85 rg"),
            "qpdf highlights the selected row after /BBox normalization"
        );
    }

    fn state_appearance_pdf() -> Vec<u8> {
        pdf_with_objects(&[
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /DR <<>> /DA (/Helv 12 Tf 0 g) >> >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>".to_string(),
            "<< /Type /Annot /Subtype /Widget /FT /Tx /V (Hello) /Rect [10 10 200 30] /AP << /N << /On 5 0 R >> >> /AS /On >>".to_string(),
            "<< /Type /XObject /Subtype /Form /BBox [0 0 190 20] /Length 4 >>\nstream\nq Q\nendstream".to_string(),
        ])
    }

    #[test]
    fn canonical_tx_uses_qpdf_macroman_conversion() {
        let mut pdf = Pdf::open(Cursor::new(dr_font_tx_pdf(
            Some("MacRomanEncoding"),
            "<e9>",
        )))
        .expect("parse");
        let reference =
            render_text_field_canonical(&mut pdf, ObjectRef::new(4, 0), ObjectRef::new(4, 0))
                .expect("generate")
                .expect("Tx handled");
        let stream = generated_stream(&mut pdf, reference);
        let data = stream
            .get_stream_data(crate::DecodeLevel::Generalized)
            .expect("filtered appearance data");
        assert!(data.windows(b"<8e>".len()).any(|window| window == b"<8e>"));
    }

    #[test]
    fn qpdf_choice_builder_ignores_quadding_and_selects_visible_rows() {
        let content = build_qpdf_choice_appearance_content(
            b"/Helv 10 Tf 0 g",
            b"B",
            &[b"A".to_vec(), b"B".to_vec(), b"C".to_vec()],
            Rectangle::new(0.0, 0.0, 100.0, 36.0),
            10.0,
            false,
        );
        assert!(content
            .windows(b"0.85 0.85 0.85 rg".len())
            .any(|window| { window == b"0.85 0.85 0.85 rg" }));
        assert!(content
            .windows(b"(B) Tj".len())
            .any(|window| window == b"(B) Tj"));
    }

    #[test]
    fn substitute_da_tf_follows_qpdf_tolerance_and_missing_operator() {
        assert_eq!(
            substitute_da_tf_operand(b"/Helv 12 Tf 0 g", 12.0005),
            b"/Helv 12 Tf 0 g"
        );
        assert_eq!(
            substitute_da_tf_operand(b"/Helv 12 Tf 0 g", 11.0),
            b"/Helv 11 Tf 0 g"
        );
        assert_eq!(substitute_da_tf_operand(b"0 Tf 0 g", 11.0), b"11 Tf 0 g");
        assert_eq!(substitute_da_tf_operand(b"0 g", 11.0), b"0 g");
    }

    /// qpdf's `TfFinder` sees the bad hexstring as a raw token and still
    /// records the later `Tf` (`QPDFFormFieldObjectHelper.cc:689-711`), so a
    /// malformed token before the operator must not leave `0 Tf` in place.
    #[test]
    fn substitute_da_tf_recovers_after_a_malformed_token() {
        assert_eq!(
            substitute_da_tf_operand(b"<0g> /Helv 0 Tf 0 g", 11.0),
            b"<0g> /Helv 11 Tf 0 g"
        );
    }

    #[test]
    fn fmt_f64_matches_qpdf_numeric_formatting() {
        assert_eq!(fmt_f64(12.0), "12");
        assert_eq!(fmt_f64(1.5), "1.5");
        assert_eq!(fmt_f64(0.00001), "0");
        assert_eq!(fmt_f64(f64::NAN), "0");
    }
}
