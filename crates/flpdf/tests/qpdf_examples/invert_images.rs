//! `examples/pdf-invert-images.cc` and `examples/qtest/invert-images.test`.
//!
//! The output holds Flate streams, so the byte comparison needs zlib's
//! encoder (the `qpdf-zlib-compat` feature).

use super::{fixture, write_to_vec};
use flpdf::pipeline::{Discard, Pipeline};
use flpdf::{
    DecodeLevel, ObjGen, ObjectHandle, PageDocumentHelper, PageObjectHelper, Pdf,
    StreamDataProvider, STREAM_ENCODE_COMPRESS,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Default)]
struct ImageInverter {
    copied_images: RefCell<BTreeMap<ObjGen, ObjectHandle>>,
}

impl ImageInverter {
    fn register_image(&self, image: &ObjectHandle, this: Rc<dyn StreamDataProvider>) {
        let og = image.get_obj_gen();
        if self.copied_images.borrow().contains_key(&og) {
            return;
        }
        self.copied_images
            .borrow_mut()
            .insert(og, image.copy_stream().unwrap());
        image
            .replace_stream_data_provider(
                this,
                Some(ObjectHandle::null()),
                Some(ObjectHandle::null()),
            )
            .unwrap();
    }
}

impl StreamDataProvider for ImageInverter {
    fn provide_stream_data_by_qpdf_obj_gen(
        &self,
        og: ObjGen,
        pipeline: &mut dyn Pipeline,
    ) -> flpdf::Result<()> {
        let data = self.copied_images.borrow()[&og].get_stream_data(DecodeLevel::All)?;
        for byte in data.iter() {
            pipeline.write(&[0xff - byte])?;
        }
        pipeline.finish()?;
        Ok(())
    }
}

fn run(infilename: &str) -> Vec<u8> {
    let mut qpdf =
        Pdf::open_file_with_options(fixture("invert-images", infilename), Default::default())
            .unwrap();
    let inv = Rc::new(ImageInverter::default());
    let p: Rc<dyn StreamDataProvider> = inv.clone();
    for page in PageDocumentHelper::new(&mut qpdf).get_all_pages().unwrap() {
        let images = PageObjectHelper::from_object_handle(page, &mut qpdf)
            .get_images()
            .unwrap();
        for image in images.values() {
            let image_dict = image.try_get_stream_dict().unwrap();
            let color_space = image_dict.try_get_key(b"/ColorSpace").unwrap();
            let bits_per_component = image_dict.try_get_key(b"/BitsPerComponent").unwrap();
            let mut filtering_attempted = false;
            let filtered = image
                .pipe_stream_data(
                    &mut Discard,
                    &mut filtering_attempted,
                    STREAM_ENCODE_COMPRESS,
                    DecodeLevel::All,
                    false,
                    false,
                )
                .unwrap();
            // flpdf's isNameAndEquals takes the name without its leading slash.
            if filtered
                && color_space.try_is_name_and_equals(b"DeviceGray").unwrap()
                && bits_per_component.try_is_integer().unwrap()
                && bits_per_component.try_get_int_value().unwrap() == 8
            {
                inv.register_image(image, Rc::clone(&p));
            }
        }
    }
    write_to_vec(&mut qpdf, |w| w.set_static_id(true))
}

#[test]
fn invert_images_matches_qpdf() {
    let bytes = run("in.pdf");
    assert!(
        bytes == std::fs::read(fixture("invert-images", "out.pdf")).unwrap(),
        "a.pdf differs from qpdf's out.pdf"
    );
}
