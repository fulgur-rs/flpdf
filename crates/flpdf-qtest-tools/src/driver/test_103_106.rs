//! test_103 through test_106 (qpdf 12.4.4 `qpdf/test_driver.cc:3602-3806`).

use std::ffi::OsStr;
use std::io::{Read, Seek, Write};

use flpdf::{NameTree, Pdf};

use super::emit_new_diagnostics;
use crate::output::write_bytes;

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
