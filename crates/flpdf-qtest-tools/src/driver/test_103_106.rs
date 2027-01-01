//! test_103 through test_106 (qpdf 12.4.4 `qpdf/test_driver.cc:3602-3806`).

use std::ffi::OsStr;
use std::io::{Read, Seek, Write};

use flpdf::{
    AcroFormDocumentHelper, FormFieldObjectHelper, NameTree, ObjectHandle, ObjectRef, Pdf,
    PdfWriter,
};

use super::emit_new_diagnostics;
use crate::output::write_bytes;

pub(crate) fn run_test_103<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    let Some(arg2) = arg2 else {
        // For issue-1846.pdf: constructing the document helper removes the
        // /Parent of each field in /Fields that its parent doesn't list as a
        // kid.
        let constructed = AcroFormDocumentHelper::new(pdf).map(drop);
        emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
        constructed?;
        let object = |pdf: &mut Pdf<R>, id| pdf.get_object_handle(ObjectRef::new(id, 0));
        let six = object(pdf, 6);
        let five = object(pdf, 5);
        assert!(six.try_get_key(b"/Parent")?.is_same_object_as(&five));
        assert!(!object(pdf, 7).try_has_key(b"/Parent")?);
        assert!(!object(pdf, 8).try_has_key(b"/Parent")?);
        for (id, expected) in [(5, "f0"), (6, "f0.f1"), (7, "g0"), (8, "g1")] {
            let name = FormFieldObjectHelper::new(ObjectRef::new(id, 0), pdf)
                .get_fully_qualified_name()?;
            assert_eq!(name, expected);
        }
        return Ok(());
    };
    // Read the field with object number arg2 through the field helper,
    // without the document helper.
    let id = arg2
        .to_str()
        .and_then(|arg| arg.parse::<u32>().ok())
        .expect("test 103 takes an object number");
    let mut field = FormFieldObjectHelper::new(ObjectRef::new(id, 0), pdf);
    let name = field.get_fully_qualified_name()?;
    let (top_level, _) = field.get_top_level_field()?;
    drop(field);
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    writeln!(stdout, "{name}")?;
    let object_gen = top_level.get_obj_gen();
    writeln!(
        stdout,
        "top-level field: {} {}",
        object_gen.get_obj(),
        object_gen.get_gen()
    )?;
    Ok(())
}

pub(crate) fn run_test_104<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    if arg2.is_some_and(|arg| arg == "oscillate") {
        // Moving back and forth through a valid tree enters its nodes many
        // more times than the file has objects without being mistaken for a
        // tree whose nodes are reachable more than once. Crafted for
        // name-tree.pdf.
        let mut ntoh = NameTree::new(pdf.trailer_key_handle(b"QTest"));
        let mut iter = ntoh.begin(pdf)?;
        let first = iter.current().expect("name-tree.pdf is not empty").0;
        let last = ntoh
            .last(pdf)?
            .current()
            .expect("name-tree.pdf is not empty")
            .0;
        for _ in 0..100 {
            while iter.current().expect("iteration stays in the tree").0 != last {
                iter.next(&mut ntoh, pdf)?;
                assert!(iter != ntoh.end());
            }
            while iter.current().expect("iteration stays in the tree").0 != first {
                iter.previous(&mut ntoh, pdf)?;
                assert!(iter != ntoh.end());
            }
        }
        write!(stdout, "oscillated between ")?;
        write_bytes(stdout, &first)?;
        write!(stdout, " and ")?;
        write_bytes(stdout, &last)?;
        writeln!(stdout)?;
        return Ok(());
    }
    // Iterate through the embedded files name tree with the public helper,
    // which, unlike the embedded file document helper, doesn't validate the
    // tree first.
    let tree = pdf
        .root_handle()?
        .try_get_key(b"/Names")?
        .try_get_key(b"/EmbeddedFiles")?;
    let mut ntoh = NameTree::new(tree);
    let begin = ntoh.begin(pdf);
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    let mut iter = begin?;
    while let Some((name, _)) = iter.current() {
        write!(stdout, "forward: ")?;
        write_bytes(stdout, &name)?;
        writeln!(stdout)?;
        let next = iter.next(&mut ntoh, pdf);
        emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
        next?;
    }
    let last = ntoh.last(pdf);
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    let mut iter = last?;
    while iter != ntoh.end() {
        let (name, _) = iter.current().expect("a cursor short of end has an item");
        write!(stdout, "backward: ")?;
        write_bytes(stdout, &name)?;
        writeln!(stdout)?;
        let previous = iter.previous(&mut ntoh, pdf);
        emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
        previous?;
    }
    Ok(())
}

fn repeat(s: &[u8], n: usize) -> Vec<u8> {
    s.repeat(n)
}

pub(crate) fn run_test_105<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    filename: &[u8],
    _arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    // Truncation of long fully qualified names. The fields are built here so
    // that each one's partial names sit beside its expected fully qualified
    // name.
    let marker = "-qpdf-truncated-";
    let fields = ObjectHandle::array(Vec::new());
    pdf.root_handle()?.replace_key(
        b"/AcroForm",
        ObjectHandle::dictionary(vec![(b"/Fields".to_vec(), fields.clone())]),
    )?;
    let add_field = |pdf: &mut Pdf<R>, parent: Option<&ObjectHandle>, t: Vec<u8>| {
        let field = pdf.make_indirect_object_handle(ObjectHandle::dictionary(vec![
            (b"/FT".to_vec(), ObjectHandle::name(b"Tx".to_vec())),
            (b"/T".to_vec(), ObjectHandle::string(t)),
        ]))?;
        match parent {
            None => fields.append_array_item(field.clone())?,
            Some(parent) => {
                field.replace_key(b"/Parent", parent.clone())?;
                if !parent.try_has_key(b"/Kids")? {
                    parent.replace_key(b"/Kids", ObjectHandle::array(Vec::new()))?;
                }
                parent
                    .try_get_key(b"/Kids")?
                    .append_array_item(field.clone())?;
            }
        }
        flpdf::Result::Ok(field)
    };
    let text = |s: &str, n: usize| s.repeat(n);
    let mut expected: Vec<(ObjectHandle, String)> = Vec::new();

    let at_limit = text("a", 4096);
    expected.push((
        add_field(pdf, None, at_limit.clone().into_bytes())?,
        at_limit,
    ));
    // UTF-16 names at the limit, which take twice as many bytes before
    // conversion, and one over
    let utf16 = |unit: &[u8], n: usize| [b"\xfe\xff".as_slice(), &repeat(unit, n)].concat();
    expected.push((
        add_field(pdf, None, utf16(b"\x00\x62", 4096))?,
        text("b", 4096),
    ));
    let c = add_field(pdf, None, utf16(b"\x00\x63", 2048))?;
    expected.push((
        add_field(pdf, Some(&c), utf16(b"\x00\x64", 2047))?,
        text("c", 2048) + "." + &text("d", 2047),
    ));
    expected.push((
        add_field(pdf, None, utf16(b"\x00\x65", 4097))?,
        text("e", 1365) + marker + &text("e", 1365),
    ));
    expected.push((
        add_field(pdf, None, (text("x", 2000) + &text("y", 2097)).into_bytes())?,
        text("x", 1365) + marker + &text("y", 1365),
    ));

    // The ends span partial names, and the middle one is long enough to be
    // cut before conversion.
    let r = add_field(pdf, None, text("r", 1000).into_bytes())?;
    expected.push((r.clone(), text("r", 1000)));
    let m = add_field(pdf, Some(&r), text("m", 8000).into_bytes())?;
    expected.push((
        m.clone(),
        text("r", 1000) + "." + &text("m", 364) + marker + &text("m", 1365),
    ));
    expected.push((
        add_field(pdf, Some(&m), text("l", 1000).into_bytes())?,
        text("r", 1000) + "." + &text("m", 364) + marker + &text("m", 364) + "." + &text("l", 1000),
    ));

    // PDFDocEncoding 0xe9 is é, two bytes in UTF-8, so the ends must not
    // split one.
    expected.push((
        add_field(pdf, None, repeat(b"\xe9", 2100))?,
        text("é", 682) + marker + &text("é", 682),
    ));

    // UTF-16: 猫 is three bytes in UTF-8. 😀 is a surrogate pair, which the
    // cuts before conversion break; the broken characters are in the dropped
    // middle. An unpaired high surrogate converts to nothing.
    expected.push((
        add_field(pdf, None, utf16(b"\x73\x2b", 5000))?,
        text("猫", 455) + marker + &text("猫", 455),
    ));
    expected.push((
        add_field(pdf, None, utf16(b"\xd8\x3d\xde\x00", 2600))?,
        text("😀", 341) + marker + &text("😀", 341),
    ));
    expected.push((
        add_field(pdf, None, utf16(b"\xd8\x00", 5000))?,
        marker.to_owned(),
    ));

    // Explicit UTF-8, where the cuts before conversion break characters
    expected.push((
        add_field(
            pdf,
            None,
            [b"\xef\xbb\xbf".as_slice(), text("犬", 3000).as_bytes()].concat(),
        )?,
        text("犬", 455) + marker + &text("犬", 455),
    ));

    // A field below a field whose name is too long
    let p = add_field(pdf, None, text("p", 5000).into_bytes())?;
    expected.push((p.clone(), text("p", 1365) + marker + &text("p", 1365)));
    expected.push((
        add_field(pdf, Some(&p), b"c".to_vec())?,
        text("p", 1365) + marker + &text("p", 1363) + ".c",
    ));

    let mut helper = AcroFormDocumentHelper::new(pdf)?;
    let mut with_names = Vec::new();
    for (_, name) in &expected {
        with_names.push(helper.get_fields_with_qualified_name(name)?);
    }
    drop(helper);
    emit_new_diagnostics(pdf, diagnostics_written, filename, stdout, stderr)?;
    for ((field, name), with_name) in expected.into_iter().zip(with_names) {
        let object_ref = field.object_ref().expect("the fields are indirect");
        assert_eq!(
            FormFieldObjectHelper::from_object_handle(field, pdf).get_fully_qualified_name()?,
            name
        );
        assert_eq!(with_name, std::collections::BTreeSet::from([object_ref]));
    }
    Ok(())
}

/// test_106's `FailingPipeline`: a sink whose writes fail once more than
/// 1000 bytes are pending, and whose `finish` then fails too.
struct FailingPipeline {
    pending: usize,
}

impl flpdf::pipeline::Pipeline for FailingPipeline {
    fn identifier(&self) -> &str {
        "failing"
    }

    fn write(&mut self, data: &[u8]) -> flpdf::pipeline::PipelineResult<()> {
        self.pending += data.len();
        if self.pending > 1000 {
            return Err(flpdf::pipeline::PipelineError::runtime(
                "write failed: disk full",
            ));
        }
        Ok(())
    }

    fn finish(&mut self) -> flpdf::pipeline::PipelineResult<()> {
        if self.pending > 1000 {
            return Err(flpdf::pipeline::PipelineError::runtime(
                "flush failed: disk full",
            ));
        }
        Ok(())
    }
}

pub(crate) fn run_test_106<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    _filename: &[u8],
    _arg2: Option<&OsStr>,
    stdout: &mut dyn Write,
    _stderr: &mut dyn Write,
    _diagnostics_written: &mut usize,
) -> flpdf::Result<()> {
    // A deterministic ID keeps an MD5 stage active during the write. A write
    // error whose finish() also fails must propagate the write error instead
    // of terminating.
    let mut w = PdfWriter::new(pdf);
    w.set_output_pipeline(FailingPipeline { pending: 0 })?;
    w.set_deterministic_id(true);
    if let Err(error) = w.write() {
        writeln!(stdout, "caught: {error}")?;
    }
    Ok(())
}
