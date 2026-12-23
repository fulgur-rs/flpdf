//! `examples/qpdfjob-save-attachment.cc` and
//! `examples/qtest/save-attachment.test` (the C++ half; the C half drives
//! qpdf's C API and has no Rust counterpart).

use super::fixture;
use flpdf::job::Job;
use flpdf::pipeline::{Pipeline, PipelineHandle, PipelineResult};
use flpdf::Logger;
use std::sync::{Arc, Mutex};

/// Stands in for the example's `Pl_StdioFile` on the output file.
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Pipeline for Capture {
    fn identifier(&self) -> &str {
        "capture"
    }

    fn write(&mut self, data: &[u8]) -> PipelineResult<()> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(())
    }

    fn finish(&mut self) -> PipelineResult<()> {
        Ok(())
    }
}

#[test]
fn save_attachment() {
    let filename = fixture("qpdfjob-attachment", "attach.pdf");
    let key = "a";
    let attachment_arg = format!("--show-attachment={key}");
    let j_argv: Vec<String> = vec![
        "qpdfjob-save-attachment".to_owned(),
        filename.to_string_lossy().into_owned(),
        attachment_arg,
        "--".to_owned(),
    ];
    let bytes = Arc::new(Mutex::new(Vec::new()));
    // The example installs the save pipeline on qpdf's default logger,
    // which a new job uses. A private logger keeps this test from
    // touching state shared with the other tests in this binary.
    let logger = Logger::create();
    logger
        .set_save(
            Some(PipelineHandle::new(Capture(Arc::clone(&bytes)))),
            false,
        )
        .unwrap();
    let mut j = Job::new();
    j.set_logger(logger);
    j.initialize_from_argv(&j_argv).unwrap();
    j.run().unwrap();
    assert_eq!(
        String::from_utf8(bytes.lock().unwrap().clone())
            .unwrap()
            .replace("\r\n", "\n"),
        "quack\n"
    );
}
