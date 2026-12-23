//! `examples/qpdf-job.cc` and `examples/qtest/qpdf-job.test`.
//!
//! The three ways of driving a job (the configuration API, argv and job
//! JSON) must each write qpdf's `out.pdf`. Streams are left uncompressed,
//! so no zlib dependency is involved.

use super::{expected_text, fixture};
use flpdf::job::Job;
use flpdf::WriterConfiguration;
use std::path::{Path, PathBuf};

/// Run the example from a scratch directory holding a copy of `in.pdf`,
/// as qtest does with `chdir("qpdf-job")`.
fn scratch_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("flpdf-qpdf-job-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(fixture("qpdf-job", "in.pdf"), dir.join("in.pdf")).unwrap();
    dir
}

fn out1(dir: &Path) -> String {
    let mut j = Job::new();
    let mut writer = WriterConfiguration::default();
    writer.set_static_id(true); // for testing only
    writer.set_compress_streams(false); // avoid dependency on zlib output
                                        // flpdf's configuration API has no fluent `pages()`/`linearize()` yet;
                                        // these calls set the same job options.
    j.config()
        .input_file(dir.join("in.pdf"))
        .unwrap()
        .output_file(dir.join("out1.pdf"))
        .unwrap()
        .add_page_spec(".", "1", None)
        .unwrap()
        .writer_configuration(writer)
        .check_configuration()
        .unwrap();
    j.set_linearization(true, None);
    j.run().unwrap();
    format!("out1 status: {}\n", j.get_exit_code() as i32)
}

fn out2(dir: &Path) -> String {
    let path = |name: &str| dir.join(name).to_string_lossy().into_owned();
    let new_argv: Vec<String> = vec![
        "qpdf-job".to_owned(),
        path("in.pdf"),
        path("out2.pdf"),
        "--linearize".to_owned(),
        "--pages".to_owned(),
        ".".to_owned(),
        "1".to_owned(),
        "--".to_owned(),
        "--static-id".to_owned(),
        "--compress-streams=n".to_owned(), // avoid dependency on zlib output
    ];
    let mut j = Job::new();
    j.initialize_from_argv(&new_argv).unwrap();
    j.run().unwrap();
    format!("out2 status: {}\n", j.get_exit_code() as i32)
}

fn out3(dir: &Path) -> String {
    let json = format!(
        r#"{{
  "inputFile": {in_pdf:?},
  "outputFile": {out_pdf:?},
  "staticId": "",
  "linearize": "",
  "compressStreams": "n",
  "pages": [
    {{
      "file": ".",
      "range": "1"
    }}
  ]
}}
"#,
        in_pdf = dir.join("in.pdf").to_string_lossy(),
        out_pdf = dir.join("out3.pdf").to_string_lossy(),
    );
    let mut j = Job::new();
    j.initialize_from_json(&json).unwrap();
    j.run().unwrap();
    format!("out3 status: {}\n", j.get_exit_code() as i32)
}

#[test]
fn qpdf_job_writes_the_same_file_three_ways() {
    let dir = scratch_dir("all");
    let out = out1(&dir) + &out2(&dir) + &out3(&dir);
    assert_eq!(out, expected_text("qpdf-job", "out"));
    let expected = std::fs::read(fixture("qpdf-job", "out.pdf")).unwrap();
    for i in 1..=3 {
        let actual = std::fs::read(dir.join(format!("out{i}.pdf"))).unwrap();
        assert!(actual == expected, "out{i}.pdf differs from qpdf's out.pdf");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
