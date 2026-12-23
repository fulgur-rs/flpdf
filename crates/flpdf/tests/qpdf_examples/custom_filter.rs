//! `examples/pdf-custom-filter.cc` and `examples/qtest/custom-filter.test`.
//!
//! The output holds Flate streams, so the byte comparison needs zlib's
//! encoder (the `qpdf-zlib-compat` feature).

use super::{fixture, write_to_vec};
use flpdf::pipeline::{Pipeline, PipelineRef, PipelineResult};
use flpdf::{
    register_stream_filter, DecodeLevel, ObjGen, ObjectHandle, OwnedDecodePipeline, Pdf, Result,
    StreamDataProvider, StreamFilter,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

/// `Pl_XOR`: XOR every byte with a one-byte key.
struct PlXor<'a> {
    next: PipelineRef<'a>,
    key: u8,
}

impl Pipeline for PlXor<'_> {
    fn identifier(&self) -> &str {
        "xor"
    }

    fn write(&mut self, data: &[u8]) -> PipelineResult<()> {
        for byte in data {
            self.next.write(&[byte ^ self.key])?;
        }
        Ok(())
    }

    fn finish(&mut self) -> PipelineResult<()> {
        self.next.finish()
    }
}

/// `SF_XORDecode`.
#[derive(Default)]
struct SfXorDecode {
    key: u8,
}

impl StreamFilter for SfXorDecode {
    fn set_decode_params(&mut self, decode_parms: &ObjectHandle) -> Result<bool> {
        let buf = match decode_parms
            .try_get_key(b"/KeyStream")
            .and_then(|key_stream| key_stream.get_stream_data(DecodeLevel::Generalized))
        {
            Ok(buf) => buf,
            Err(e) => {
                eprintln!("Error extracting key for /XORDecode: {e}");
                return Ok(false);
            }
        };
        if buf.len() != 1 {
            return Ok(false);
        }
        self.key = buf[0];
        Ok(true)
    }

    fn get_decode_pipeline<'a>(
        &mut self,
        next: PipelineRef<'a>,
    ) -> Result<OwnedDecodePipeline<'a>> {
        Ok(OwnedDecodePipeline::Stage(Box::new(PlXor {
            next,
            key: self.key,
        })))
    }

    fn is_specialized_compression(&self) -> bool {
        true
    }
}

/// `StreamReplacer`.
#[derive(Default)]
struct StreamReplacer {
    copied_streams: RefCell<BTreeMap<ObjGen, ObjectHandle>>,
    keys: RefCell<BTreeMap<ObjGen, u8>>,
}

impl StreamReplacer {
    fn maybe_replace(
        &self,
        og: ObjGen,
        stream: &ObjectHandle,
        pipeline: Option<&mut dyn Pipeline>,
        dict_updates: Option<&ObjectHandle>,
    ) -> Result<bool> {
        let dict = stream.try_get_stream_dict()?;
        let mark = dict.try_get_key(b"/DoXOR")?;
        if !(mark.try_is_bool()? && mark.try_get_bool_value()?) {
            return Ok(false);
        }
        let Ok(out) = stream.get_stream_data(DecodeLevel::Generalized) else {
            return Ok(false);
        };
        if let Some(dict_updates) = dict_updates {
            dict_updates.replace_key(b"/OrigLength", ObjectHandle::integer(out.len() as i64))?;
            let key = (og.get_obj() as i64 * out.len() as i64) & 0xff;
            self.keys.borrow_mut().insert(og, key as u8);
        }
        if let Some(pipeline) = pipeline {
            let key = self.keys.borrow().get(&og).copied().unwrap_or_default();
            let mut p = PlXor {
                next: PipelineRef::Borrowed(pipeline),
                key,
            };
            p.write(&out)?;
            p.finish()?;
        }
        Ok(true)
    }

    fn register_stream(
        &self,
        pdf: &Pdf<Box<dyn flpdf::ReadSeek>>,
        stream: &ObjectHandle,
        this: Rc<dyn StreamDataProvider>,
    ) -> Result<()> {
        let og = stream.get_obj_gen();
        if self.copied_streams.borrow().contains_key(&og) {
            return Ok(());
        }
        self.copied_streams
            .borrow_mut()
            .insert(og, ObjectHandle::null());
        let dict_updates = ObjectHandle::dictionary(Vec::new());
        let should_replace = match self.maybe_replace(og, stream, None, Some(&dict_updates)) {
            Ok(value) => value,
            Err(e) => {
                stream.warn_if_possible(&format!("exception while attempting to replace: {e}"))?;
                false
            }
        };
        if should_replace {
            let copy = stream.copy_stream()?;
            self.copied_streams.borrow_mut().insert(og, copy);
            let dict = stream.try_get_stream_dict()?;
            for k in dict_updates.try_get_keys()? {
                dict.replace_key(&k, dict_updates.try_get_key(&k)?)?;
            }
            let key = self.keys.borrow()[&og];
            let dp_stream = pdf.new_stream_with_data(Rc::new(vec![key]))?;
            let decode_parms = ObjectHandle::dictionary(vec![(b"/KeyStream".to_vec(), dp_stream)]);
            stream.replace_stream_data_provider(
                this,
                Some(ObjectHandle::name(b"XORDecode".to_vec())),
                Some(decode_parms),
            )?;
            let protect = dict.try_get_key(b"/ProtectXOR")?;
            if protect.try_is_bool()? && protect.try_get_bool_value()? {
                stream.set_filter_on_write(false)?;
            }
        }
        Ok(())
    }
}

impl StreamDataProvider for StreamReplacer {
    fn provide_stream_data_by_qpdf_obj_gen(
        &self,
        og: ObjGen,
        pipeline: &mut dyn Pipeline,
    ) -> Result<()> {
        let orig = self.copied_streams.borrow()[&og].clone();
        if !self.maybe_replace(og, &orig, Some(pipeline), None)? {
            return Err(flpdf::Error::Internal(
                "should_replace return false in provideStreamData".to_owned(),
            ));
        }
        Ok(())
    }
}

fn process(infilename: &str, decode_specialized: bool) -> Vec<u8> {
    register_stream_filter(b"/XORDecode", || Ok(SfXorDecode::default()));
    let mut qpdf =
        Pdf::open_file_with_options(fixture("custom-filter", infilename), Default::default())
            .unwrap();
    let replacer = Rc::new(StreamReplacer::default());
    let p: Rc<dyn StreamDataProvider> = replacer.clone();
    for o in qpdf.get_all_objects().unwrap() {
        if o.try_is_stream().unwrap() {
            replacer.register_stream(&qpdf, &o, Rc::clone(&p)).unwrap();
        }
    }
    write_to_vec(&mut qpdf, |w| {
        if decode_specialized {
            w.set_decode_level(DecodeLevel::Specialized);
        }
        w.set_static_id(true);
    })
}

#[test]
fn decode_generalized() {
    let bytes = process("input.pdf", false);
    assert!(
        bytes == std::fs::read(fixture("custom-filter", "generalized.pdf")).unwrap(),
        "output differs from qpdf's generalized.pdf"
    );
}

#[test]
fn decode_specialized() {
    let bytes = process("input.pdf", true);
    assert!(
        bytes == std::fs::read(fixture("custom-filter", "specialized.pdf")).unwrap(),
        "output differs from qpdf's specialized.pdf"
    );
}
