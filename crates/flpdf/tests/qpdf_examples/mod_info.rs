//! `examples/pdf-mod-info.cc` and `examples/qtest/mod-info.test`.

use super::{expected_text, fixture, write_to_vec};
use flpdf::{ObjectHandle, Pdf, StreamDataMode};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;

const WHOAMI: &str = "pdf-mod-info";

/// What a run of the program leaves behind: stdout, stderr, exit status,
/// and the bytes written to the output file, if any.
#[derive(Default)]
struct Outcome {
    stdout: String,
    stderr: String,
    status: i32,
    output: Option<Vec<u8>>,
}

fn usage() -> Outcome {
    Outcome {
        stderr: format!(
            "Usage: {WHOAMI} --in in_file [--out out_file] [--key key [--val val]?]+\n\
             Modifies/Adds/Removes PDF /Info entries in the in_file\n\
             and stores the result in out_file\n\
             Special mode: {WHOAMI} --dump file\n\
             dumps all /Info entries to stdout\n"
        ),
        status: 2,
        ..Outcome::default()
    }
}

fn open(bytes: Vec<u8>) -> Pdf<std::io::Cursor<Arc<[u8]>>> {
    Pdf::open_mem(Arc::from(bytes)).unwrap()
}

fn dump_info_dict<R: std::io::Read + std::io::Seek>(pdf: &mut Pdf<R>, os: &mut String) {
    let trailer = pdf.trailer();
    if trailer.try_has_key(b"/Info").unwrap() {
        let mut items = trailer
            .try_get_key(b"/Info")
            .unwrap()
            .try_dict_items()
            .unwrap()
            .begin();
        while !items.is_end() {
            let item = items.current();
            let value = &item.value;
            let val = if value.try_is_string().unwrap() {
                value.try_get_string_value().unwrap()
            } else if value.try_is_name().unwrap() {
                value.try_get_name().unwrap()
            } else {
                value.unparse_resolved().unwrap()
            };
            writeln!(
                os,
                "{}:\t{}",
                String::from_utf8_lossy(&item.key[1..]),
                String::from_utf8_lossy(&val)
            )
            .unwrap();
            items.next();
        }
    }
}

/// `main`, with files read from `files` (a name to bytes map standing in
/// for the working directory).
fn run(args: &[&str], files: &BTreeMap<&str, Vec<u8>>) -> Outcome {
    if args.len() == 2 && args[0] == "--dump" {
        let mut outcome = Outcome::default();
        let mut pdf = open(files[args[1]].clone());
        dump_info_dict(&mut pdf, &mut outcome.stdout);
        return outcome;
    }
    let mut static_id = false;
    let mut keys = BTreeMap::<String, String>::new();
    let mut fl_in = None;
    let mut fl_out = None;
    let mut cur_key = String::new();
    let mut i = 0;
    while i < args.len() {
        let has_next = i + 1 < args.len();
        match args[i] {
            "--in" if has_next => {
                i += 1;
                fl_in = Some(args[i]);
            }
            "--out" if has_next => {
                i += 1;
                fl_out = Some(args[i]);
            }
            "--static-id" => static_id = true,
            "--key" if has_next => {
                i += 1;
                cur_key = args[i].to_string();
                if !cur_key.starts_with('/') {
                    cur_key = format!("/{cur_key}");
                }
                keys.insert(cur_key.clone(), String::new());
            }
            "--val" if has_next => {
                i += 1;
                if cur_key.is_empty() {
                    return usage();
                }
                keys.insert(std::mem::take(&mut cur_key), args[i].to_string());
            }
            _ => return usage(),
        }
        i += 1;
    }
    let Some(fl_in) = fl_in else {
        return usage();
    };
    let _fl_out = fl_out.unwrap_or(fl_in);
    if keys.is_empty() {
        return usage();
    }
    let mut file = open(files[fl_in].clone());
    let filetrailer = file.trailer();
    let mut fileinfo: Option<ObjectHandle> = None;
    for (key, value) in &keys {
        let info = fileinfo.get_or_insert_with(|| {
            if filetrailer.try_has_key(b"/Info").unwrap() {
                filetrailer.try_get_key(b"/Info").unwrap()
            } else {
                let info = ObjectHandle::dictionary(Vec::new());
                filetrailer.replace_key(b"/Info", info.clone()).unwrap();
                info
            }
        });
        if value.is_empty() {
            info.remove_key(key.as_bytes()).unwrap();
        } else {
            let mut elt = ObjectHandle::string(value.as_bytes().to_vec());
            elt.make_direct().unwrap();
            info.replace_key(key.as_bytes(), elt).unwrap();
        }
    }
    let output = write_to_vec(&mut file, |w| {
        w.set_stream_data_mode(StreamDataMode::Preserve);
        w.set_linearization(true);
        w.set_static_id(static_id);
    });
    Outcome {
        output: Some(output),
        ..Outcome::default()
    }
}

fn files() -> BTreeMap<&'static str, Vec<u8>> {
    [
        "source1.pdf",
        "source2.pdf",
        "empty-info.pdf",
        "no-info.pdf",
    ]
    .into_iter()
    .map(|name| {
        let bytes = std::fs::read(fixture("mod-info", &format!("files/{name}"))).unwrap();
        (name, bytes)
    })
    .collect()
}

/// qtest's `qpdf --static-id --no-original-object-ids -qdf <out> -`.
fn qdf(bytes: Vec<u8>) -> Vec<u8> {
    let mut pdf = open(bytes);
    write_to_vec(&mut pdf, |w| {
        w.set_static_id(true);
        w.set_suppress_original_object_ids(true);
        w.set_qdf_mode(true);
    })
}

#[test]
fn usage_errors() {
    let files = files();
    for args in [
        &["--in", "target.pdf"][..],
        &["--key", "abc", "--val", "def"],
        &["--key", "abc", "--val", "def", "abc"],
        &[
            "--in",
            "source1.pdf",
            "--key",
            "date",
            "--val",
            "01/01/01",
            "--val",
            "12/12/12",
        ],
    ] {
        let outcome = run(args, &files);
        assert_eq!(outcome.status, 2, "{args:?}");
        assert_eq!(
            outcome.stderr,
            expected_text("mod-info", "usage.out"),
            "{args:?}"
        );
    }
}

#[test]
fn dump() {
    let files = files();
    assert_eq!(
        run(&["--dump", "source1.pdf"], &files).stdout,
        expected_text("mod-info", "dump.out")
    );
    assert_eq!(run(&["--dump", "no-info.pdf"], &files).stdout, "");
    assert_eq!(run(&["--dump", "empty-info.pdf"], &files).stdout, "");
}

#[test]
fn modifications_match_qpdf() {
    let files = files();
    for (args, expected) in [
        (
            &[
                "--in",
                "source1.pdf",
                "--out",
                "out.pdf",
                "--key",
                "Subject",
                "--val",
                "Export Business",
            ][..],
            "1.qdf",
        ),
        (
            &[
                "--in",
                "source2.pdf",
                "--out",
                "out.pdf",
                "--key",
                "Subject",
                "--val",
                "Tammlin",
                "--key",
                "Producer",
                "--key",
                "CreationDate",
                "--val",
                "12/12",
            ],
            "2.qdf",
        ),
        (
            &[
                "--in",
                "empty-info.pdf",
                "--out",
                "out.pdf",
                "--key",
                "Subject",
                "--val",
                "Tammlin",
            ],
            "3.qdf",
        ),
        (
            &[
                "--in",
                "no-info.pdf",
                "--key",
                "Producer",
                "--val",
                "Obivan Kinobi",
            ],
            "4.qdf",
        ),
    ] {
        let args = [args, &["--static-id"]].concat();
        let outcome = run(&args, &files);
        assert_eq!(
            (outcome.status, outcome.stdout.as_str()),
            (0, ""),
            "{args:?}"
        );
        let linearized = outcome.output.unwrap();
        #[cfg(feature = "qpdf-zlib-compat")]
        {
            let golden = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
                "../../tests/golden/qpdf-examples/mod-info/linearized-{}.pdf",
                &expected[..1]
            ));
            assert!(
                linearized == std::fs::read(golden).unwrap(),
                "linearized output differs from qpdf's for {expected}"
            );
        }
        let bytes = qdf(linearized);
        assert!(
            bytes == std::fs::read(fixture("mod-info", &format!("files/{expected}"))).unwrap(),
            "output differs from qpdf's {expected}"
        );
    }
}
