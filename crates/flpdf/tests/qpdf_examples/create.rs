//! `examples/pdf-create.cc` and `examples/qtest/create.test`.
//!
//! qpdf's example also writes a `/DCTDecode` page per color space through
//! `Pl_DCT`'s encoder. flpdf does not expose a DCT encoder yet, so this port
//! covers the unfiltered and `/RunLengthDecode` pages only; the DCT pages
//! are added when the encoder becomes public.

use super::write_to_vec;
use flpdf::pipeline::{Buffer, Pipeline, PipelineRef, RunLength, RunLengthAction};
use flpdf::{
    DecodeLevel, ObjGen, ObjectHandle, PageDocumentHelper, PageInput, PageObjectHelper, Pdf,
    Result, StreamDataProvider,
};
use std::rc::Rc;

/// `ImageProvider`: six horizontal stripes of one color each.
struct ImageProvider {
    width: usize,
    stripe_height: usize,
    filter: String,
    n_stripes: usize,
    stripes: Vec<&'static [u8]>,
}

impl ImageProvider {
    fn new(color_space: &str, filter: &str) -> Self {
        let stripes: Vec<&'static [u8]> = match color_space {
            "/DeviceCMYK" => vec![
                b"\xff\x00\x00\x00",
                b"\x00\xff\x00\x00",
                b"\x00\x00\xff\x00",
                b"\xff\x00\xff\x00",
                b"\xff\xff\x00\x00",
                b"\x00\x00\x00\xff",
            ],
            "/DeviceRGB" => vec![
                b"\xff\x00\x00",
                b"\x00\xff\x00",
                b"\x00\x00\xff",
                b"\xff\x00\xff",
                b"\xff\xff\x00",
                b"\x00\x00\x00",
            ],
            "/DeviceGray" => vec![b"\xee", b"\xcc", b"\x99", b"\x66", b"\x33", b"\x00"],
            _ => Vec::new(),
        };
        Self {
            width: 400,
            stripe_height: 80,
            filter: filter.to_owned(),
            n_stripes: 6,
            stripes,
        }
    }

    fn get_width(&self) -> usize {
        self.width
    }

    fn get_height(&self) -> usize {
        self.stripe_height * self.n_stripes
    }

    fn write_stripes(&self, p: &mut dyn Pipeline) -> Result<()> {
        for stripe in &self.stripes {
            for _ in 0..self.width * self.stripe_height {
                p.write(stripe)?;
            }
        }
        p.finish()?;
        Ok(())
    }
}

impl StreamDataProvider for ImageProvider {
    fn provide_stream_data_by_qpdf_obj_gen(
        &self,
        _og: ObjGen,
        pipeline: &mut dyn Pipeline,
    ) -> Result<()> {
        if self.filter == "/RunLengthDecode" {
            let mut p = RunLength::new(
                "image encoder",
                PipelineRef::Borrowed(pipeline),
                RunLengthAction::Encode,
            );
            self.write_stripes(&mut p)
        } else {
            self.write_stripes(pipeline)
        }
    }
}

fn create_page_contents(pdf: &Pdf<impl std::io::Read + std::io::Seek>, text: &str) -> ObjectHandle {
    let contents =
        format!("BT /F1 24 Tf 72 320 Td ({text}) Tj ET\nq 244 0 0 144 184 100 cm /Im1 Do Q\n");
    pdf.new_stream_with_data(Rc::new(contents.into_bytes()))
        .unwrap()
}

fn name(name: &str) -> ObjectHandle {
    ObjectHandle::name(name.strip_prefix('/').unwrap().as_bytes().to_vec())
}

fn add_page(
    pdf: &mut Pdf<impl std::io::Read + std::io::Seek + 'static>,
    font: &ObjectHandle,
    color_space: &str,
    filter: &str,
) {
    let p = ImageProvider::new(color_space, filter);
    let width = p.get_width();
    let height = p.get_height();
    let provider: Rc<dyn StreamDataProvider> = Rc::new(p);
    let image = pdf.new_stream().unwrap();
    let image_dict =
        ObjectHandle::parse(b"<< /Type /XObject /Subtype /Image /BitsPerComponent 8 >>").unwrap();
    image_dict
        .replace_key(b"/ColorSpace", name(color_space))
        .unwrap();
    image_dict
        .replace_key(b"/Width", ObjectHandle::integer(width as i64))
        .unwrap();
    image_dict
        .replace_key(b"/Height", ObjectHandle::integer(height as i64))
        .unwrap();
    image.replace_dict(image_dict).unwrap();
    image
        .replace_stream_data_provider(
            provider,
            Some(ObjectHandle::parse(filter.as_bytes()).unwrap()),
            Some(ObjectHandle::null()),
        )
        .unwrap();

    let procset = ObjectHandle::parse(b"[/PDF /Text /ImageC]").unwrap();
    let rfont = ObjectHandle::dictionary(Vec::new());
    rfont.replace_key(b"/F1", font.clone()).unwrap();
    let xobject = ObjectHandle::dictionary(Vec::new());
    xobject.replace_key(b"/Im1", image).unwrap();
    let resources = ObjectHandle::dictionary(Vec::new());
    resources.replace_key(b"/ProcSet", procset).unwrap();
    resources.replace_key(b"/Font", rfont).unwrap();
    resources.replace_key(b"/XObject", xobject).unwrap();

    let contents = create_page_contents(pdf, &format!("{color_space} with filter {filter}"));
    let page = pdf
        .make_indirect_object_handle(
            ObjectHandle::parse(b"<< /Type /Page /MediaBox [0 0 612 392] >>").unwrap(),
        )
        .unwrap();
    page.replace_key(b"/Contents", contents).unwrap();
    page.replace_key(b"/Resources", resources).unwrap();
    PageDocumentHelper::new(pdf)
        .add_page(PageInput::target(page), false)
        .unwrap();
}

/// The example's `check`, returning its stdout.
fn check(bytes: Vec<u8>, color_spaces: &[&str], filters: &[&str]) -> String {
    let mut out = String::new();
    let n_filters = filters.len();
    let mut pdf = Pdf::open_mem_owned(bytes).unwrap();
    let pages = PageDocumentHelper::new(&mut pdf).get_all_pages().unwrap();
    assert_eq!(
        color_spaces.len() * n_filters,
        pages.len(),
        "incorrect number of pages"
    );
    let mut errors = false;
    for (index, page) in pages.into_iter().enumerate() {
        let pageno = index + 1;
        let images = PageObjectHelper::from_object_handle(page, &mut pdf)
            .get_images()
            .unwrap();
        assert_eq!(images.len(), 1, "incorrect number of images on page");
        // qpdf divides by the number of color spaces here; it has as many
        // as filters, so dividing by the filter count picks the same one.
        let desired_color_space = color_spaces[index / n_filters];
        let mut desired_filter = filters[index % n_filters];
        if desired_filter == "null" {
            desired_filter = "/FlateDecode";
        }
        let image = images.values().next().unwrap();
        let image_dict = image.try_get_stream_dict().unwrap();
        let color_space = image_dict.try_get_key(b"/ColorSpace").unwrap();
        let filter = image_dict.try_get_key(b"/Filter").unwrap();
        let mut this_errors = false;
        // flpdf's isNameAndEquals takes the name without its leading slash.
        if !filter
            .try_is_name_and_equals(&desired_filter.as_bytes()[1..])
            .unwrap()
        {
            this_errors = true;
            errors = true;
            out += &format!(
                "page {pageno}: expected filter {desired_filter}; actual filter = {}\n",
                super::unparse(&filter)
            );
        }
        if !color_space
            .try_is_name_and_equals(&desired_color_space.as_bytes()[1..])
            .unwrap()
        {
            this_errors = true;
            errors = true;
            out += &format!(
                "page {pageno}: expected color space {desired_color_space}; actual color space = {}\n",
                super::unparse(&color_space)
            );
        }
        if !this_errors {
            let actual_data = image.get_stream_data(DecodeLevel::All).unwrap();
            let provider = ImageProvider::new(desired_color_space, "null");
            let mut b_p = Buffer::new("get image data", None);
            provider
                .provide_stream_data_by_qpdf_obj_gen(ObjGen::default(), &mut b_p)
                .unwrap();
            let desired_data = b_p.get_buffer().unwrap();
            if desired_data.len() != actual_data.len() {
                out += &format!("page {pageno}: image data length mismatch\n");
                errors = true;
            } else {
                let mismatches = actual_data
                    .iter()
                    .zip(desired_data.iter())
                    .filter(|(a, d)| a != d)
                    .count();
                if mismatches > 0 {
                    out += &format!(
                        "page {pageno}: {desired_color_space}, {desired_filter}: mismatches: {mismatches} of {}\n",
                        actual_data.len()
                    );
                    errors = true;
                }
            }
        }
    }
    assert!(!errors, "errors found:\n{out}");
    out += "all checks passed\n";
    out
}

#[test]
fn create_a_simple_pdf() {
    let mut pdf = Pdf::empty().unwrap();
    let font = pdf
        .make_indirect_object_handle(
            ObjectHandle::parse(
                b"<< /Type /Font /Subtype /Type1 /Name /F1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
            )
            .unwrap(),
        )
        .unwrap();
    let color_spaces = ["/DeviceCMYK", "/DeviceRGB", "/DeviceGray"];
    let filters = ["null", "/RunLengthDecode"];
    for color_space in color_spaces {
        for filter in filters {
            add_page(&mut pdf, &font, color_space, filter);
        }
    }
    let bytes = write_to_vec(&mut pdf, |_| {});
    assert_eq!(
        check(bytes, &color_spaces, &filters),
        super::expected_text("create", "create.out")
    );
}
