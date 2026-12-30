//! AcroForm copy-order parity for qpdf 11.9.0 `--pages`.
//!
//! qpdf fixes copied annotations at each final page-selection event
//! (`libqpdf/QPDFJob.cc:2517-2584`), so a repeated page gets a fresh widget and
//! field tree and is renamed against the fields already added in that order
//! (`libqpdf/QPDFAcroFormDocumentHelper.cc:62-110`).

use assert_cmd::assert::OutputAssertExt;
use assert_cmd::Command;
use serde_json::Value;
use std::path::Path;
use std::process::Command as Shell;

const QPDF: &str = "/usr/bin/qpdf";
const EXPECTED_QPDF_VERSION: &str = "11.9.0";
const FIXTURE: &str = "../../tests/fixtures/compat/acroform-sig-widget.pdf";
const ORPHAN_WIDGET_FIXTURE: &str = "../../tests/fixtures/compat/acroform-sig-orphan-widget.pdf";
const PROVENANCE_ORDER_FIXTURES: [&str; 2] = [
    "../../tests/fixtures/compat/acroform-sig-nonterminal-parent.pdf",
    "../../tests/fixtures/compat/acroform-sig-parent-pure-widget-kid.pdf",
];
const NO_ACROFORM_FIXTURE: &str = "../../tests/fixtures/compat/link-annot-no-acroform.pdf";
const MULTI_PAGE_FIXTURE: &str =
    "../../tests/fixtures/compat/objstm-lin-acroform-widget-page1-page2.pdf";

fn qpdf_available() -> bool {
    if !Path::new(QPDF).exists() {
        return false;
    }
    match Shell::new(QPDF).arg("--version").output() {
        Ok(output) => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            stdout.lines().next().map(str::trim)
                == Some(&format!("qpdf version {EXPECTED_QPDF_VERSION}"))
        }
        Err(_) => false,
    }
}

fn acroform_json(path: &Path) -> Value {
    let output = Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--json=2", "--json-key=acroform"])
        .arg(path)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    serde_json::from_slice(&output).expect("flpdf acroform JSON")
}

fn qpdf_acroform_json(path: &Path) -> Value {
    let output = Shell::new(QPDF)
        .args(["--json=2", "--json-key=acroform"])
        .arg(path)
        .output()
        .expect("qpdf should spawn");
    assert!(
        output.status.success(),
        "qpdf acroform JSON failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("qpdf acroform JSON")
}

fn qdf(path: &Path) -> String {
    let output = Shell::new(QPDF)
        .args(["--qdf", "--object-streams=disable"])
        .arg(path)
        .arg("-")
        .output()
        .expect("qpdf should spawn");
    assert!(
        output.status.success(),
        "qpdf QDF failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn acroform_has_dr(path: &Path) -> bool {
    let text = qdf(path);
    let start = text.find("/AcroForm").expect("catalog AcroForm");
    let mut tokens = text[start + "/AcroForm".len()..].split_whitespace();
    let first = tokens.next().expect("AcroForm value");
    let object_start = if first == "<<" {
        start
    } else {
        let generation = tokens.next().expect("AcroForm generation");
        let header = format!("\n{first} {generation} obj");
        text.find(&header).expect("AcroForm object")
    };
    let end = text[object_start..]
        .find("endobj")
        .map(|offset| object_start + offset)
        .expect("AcroForm object end");
    text[object_start..end].contains("/DR")
}

fn page_object_refs(path: &Path) -> Vec<String> {
    let output = Shell::new(QPDF)
        .arg("--show-pages")
        .arg(path)
        .output()
        .expect("qpdf should spawn");
    assert!(
        output.status.success(),
        "qpdf --show-pages failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            (parts.next() == Some("page")).then(|| {
                parts.next().expect("page number");
                format!(
                    "{} {} {}",
                    parts.next().expect("page object number"),
                    parts.next().expect("page object generation"),
                    parts.next().expect("page object marker")
                )
            })
        })
        .collect()
}

fn page_annotation_object_refs(path: &Path) -> Vec<Vec<String>> {
    let text = qdf(path);
    let mut pages: Vec<Vec<String>> = Vec::new();
    let mut reading_annots = false;

    for line in text.lines() {
        if line.starts_with("%% Page ") {
            pages.push(Vec::new());
            reading_annots = false;
            continue;
        }
        if pages.is_empty() {
            continue;
        }
        if line.trim_start().starts_with("/Annots [") {
            reading_annots = true;
            continue;
        }
        if !reading_annots {
            continue;
        }
        if line.trim() == "]" {
            reading_annots = false;
            continue;
        }
        let parts: Vec<_> = line.split_whitespace().collect();
        if parts.len() == 3 && parts[2] == "R" {
            pages
                .last_mut()
                .expect("annotation list belongs to a page")
                .push(parts[..2].join(" "));
        }
    }

    pages
}

fn page_resource_shapes(path: &Path) -> Vec<String> {
    let text = qdf(path);
    let mut shapes = Vec::new();
    let mut in_page = false;

    for line in text.lines() {
        if line.starts_with("%% Page ") {
            in_page = true;
            continue;
        }
        if in_page && line.trim() == "endobj" {
            in_page = false;
            continue;
        }
        if in_page && line.trim_start().starts_with("/Resources ") {
            shapes.push(line.trim().to_owned());
        }
    }

    shapes
}

fn widget_page_position(path: &Path, partial_name: &str) -> usize {
    let text = qdf(path);
    let marker = format!("/T ({partial_name})");
    let marker_at = text.find(&marker).expect("field partial name");
    let object_at = text[..marker_at]
        .rfind(" 0 obj")
        .expect("field object header");
    let end = text[marker_at..]
        .find("endobj")
        .map(|offset| marker_at + offset)
        .expect("field object end");
    let object = &text[object_at..end];
    let mut page_ref_parts = object
        .split("/P ")
        .nth(1)
        .expect("widget /P")
        .split_whitespace();
    let page_ref = format!(
        "{} {} {}",
        page_ref_parts.next().expect("page object number"),
        page_ref_parts.next().expect("page object generation"),
        page_ref_parts.next().expect("page object marker")
    );
    page_object_refs(path)
        .iter()
        .position(|candidate| candidate.ends_with(&page_ref))
        .map(|index| index + 1)
        .expect("widget /P page")
}

fn widget_page_ref(path: &Path, partial_name: &str) -> Option<String> {
    let text = qdf(path);
    let marker = format!("/T ({partial_name})");
    let marker_at = text.find(&marker).expect("field partial name");
    let object_at = text[..marker_at]
        .rfind(" 0 obj")
        .expect("field object header");
    let end = text[marker_at..]
        .find("endobj")
        .map(|offset| marker_at + offset)
        .expect("field object end");
    let object = &text[object_at..end];
    object.split("/P ").nth(1).map(|value| {
        value
            .split_whitespace()
            .take(3)
            .collect::<Vec<_>>()
            .join(" ")
    })
}

fn observable_fields(json: &Value) -> Vec<Value> {
    json["acroform"]["fields"]
        .as_array()
        .expect("acroform fields array")
        .iter()
        .map(|field| {
            serde_json::json!({
                "partialname": field["partialname"],
                "pageposfrom1": field["pageposfrom1"],
            })
        })
        .collect()
}

fn field_object_ids(json: &Value, key: &str) -> Vec<String> {
    json["acroform"]["fields"]
        .as_array()
        .expect("acroform fields array")
        .iter()
        .map(|field| {
            field[key]
                .as_str()
                .expect("object reference string")
                .to_owned()
        })
        .collect()
}

fn annotation_object_ids(json: &Value) -> Vec<String> {
    json["acroform"]["fields"]
        .as_array()
        .expect("acroform fields array")
        .iter()
        .map(|field| {
            field["annotation"]["object"]
                .as_str()
                .expect("annotation object reference")
                .to_owned()
        })
        .collect()
}

fn assert_distinct_ids(ids: &[String], description: &str) {
    assert_distinct_ids_count(ids, 3, description);
}

fn assert_distinct_ids_count(ids: &[String], expected: usize, description: &str) {
    assert_eq!(ids.len(), expected, "{description} count");
    assert_eq!(
        ids.iter().collect::<std::collections::BTreeSet<_>>().len(),
        expected,
        "qpdf copies each final-page {description} independently"
    );
}

#[test]
fn repeated_and_foreign_pages_fix_acroform_in_final_order() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE);
    // Distinct literal paths intentionally make qpdf treat the first and
    // second occurrence as separate page-spec sources, while the third
    // occurrence repeats the primary source page.
    let first = temp.path().join("first.pdf");
    let second = temp.path().join("second.pdf");
    std::fs::copy(&fixture, &first).expect("copy first source");
    std::fs::copy(&fixture, &second).expect("copy second source");

    let qpdf_output = temp.path().join("qpdf.pdf");
    let qpdf_status = Shell::new(QPDF)
        .arg(&first)
        .args(["--pages"])
        .arg(&first)
        .arg("1")
        .arg(&second)
        .arg("1")
        .arg(&first)
        .arg("1")
        .args(["--"])
        .arg(&qpdf_output)
        .status()
        .expect("qpdf should spawn");
    assert!(qpdf_status.success(), "qpdf --pages should succeed");

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&first)
        .args(["--pages"])
        .arg(&first)
        .arg("1")
        .arg(&second)
        .arg("1")
        .arg(&first)
        .arg("1")
        .args(["--"])
        .arg(&flpdf_output)
        .assert()
        .success();

    let qpdf_json = qpdf_acroform_json(&qpdf_output);
    let flpdf_json = acroform_json(&flpdf_output);
    assert_eq!(
        observable_fields(&flpdf_json),
        observable_fields(&qpdf_json),
        "AcroForm field order/names must follow qpdf's final page order"
    );
    assert_eq!(
        observable_fields(&qpdf_json),
        vec![
            serde_json::json!({"partialname": "Approval", "pageposfrom1": 1}),
            serde_json::json!({"partialname": "Approval+1", "pageposfrom1": 2}),
            serde_json::json!({"partialname": "Approval+2", "pageposfrom1": 3}),
        ]
    );

    for json in [&qpdf_json, &flpdf_json] {
        assert_distinct_ids(&field_object_ids(json, "object"), "field objects");
        assert_distinct_ids(&annotation_object_ids(json), "annotation objects");
    }

    // qpdf 12.4.3 points a copied widget's /P at the page it was copied to
    // (`QPDFAcroFormDocumentHelper.cc:1166-1168`); qpdf 11.9.0 kept page 1.
    assert_eq!(
        widget_page_position(&flpdf_output, "Approval+2"),
        3,
        "the repeated primary widget's /P must point at its new page"
    );
}

#[test]
fn repeated_single_source_acroform_copies_each_page_occurrence() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE);
    let source = temp.path().join("source.pdf");
    std::fs::copy(&fixture, &source).expect("copy source");

    let qpdf_output = temp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .arg(&source)
        .args(["--pages"])
        .arg(&source)
        .arg("1")
        .arg(&source)
        .arg("1")
        .args(["--"])
        .arg(&qpdf_output)
        .assert()
        .success();

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&source)
        .args(["--pages"])
        .arg(&source)
        .arg("1")
        .arg(&source)
        .arg("1")
        .args(["--"])
        .arg(&flpdf_output)
        .assert()
        .success();

    let qpdf_json = qpdf_acroform_json(&qpdf_output);
    let flpdf_json = acroform_json(&flpdf_output);
    assert_eq!(
        observable_fields(&flpdf_json),
        observable_fields(&qpdf_json),
        "same-source repeated pages must preserve qpdf field order and names"
    );
    assert_distinct_ids_count(
        &field_object_ids(&flpdf_json, "object"),
        2,
        "same-source field objects",
    );
    assert_distinct_ids_count(
        &annotation_object_ids(&flpdf_json),
        2,
        "same-source annotation objects",
    );
    // qpdf 12.4.3 points a copied widget's /P at the page it was copied to
    // (`QPDFAcroFormDocumentHelper.cc:1166-1168`); qpdf 11.9.0 kept page 1.
    assert_eq!(
        widget_page_position(&flpdf_output, "Approval+1"),
        2,
        "same-source repeated widget /P must point at its new page"
    );
}

#[test]
fn repeated_primary_then_foreign_pages_rename_fields_per_occurrence() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat/form-fields-and-annotations.pdf");
    let primary = temp.path().join("primary.pdf");
    let foreign = temp.path().join("foreign.pdf");
    std::fs::copy(&fixture, &primary).expect("copy primary");
    std::fs::copy(&fixture, &foreign).expect("copy foreign");

    let qpdf_output = temp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1,1")
        .arg(&foreign)
        .arg("1,1")
        .args(["--"])
        .arg(&qpdf_output)
        .assert()
        .success();

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1,1")
        .arg(&foreign)
        .arg("1,1")
        .args(["--"])
        .arg(&flpdf_output)
        .assert()
        .success();

    assert_eq!(
        observable_fields(&acroform_json(&flpdf_output)),
        observable_fields(&qpdf_acroform_json(&qpdf_output)),
        "field names must be resolved in qpdf's final page-occurrence order"
    );
}

#[test]
fn multi_source_pages_do_not_reapply_auto_resource_pruning_after_copy() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat/form-fields-and-annotations.pdf");
    let primary = temp.path().join("primary.pdf");
    let foreign = temp.path().join("foreign.pdf");
    std::fs::copy(&fixture, &primary).expect("copy primary");
    std::fs::copy(&fixture, &foreign).expect("copy foreign");

    let qpdf_output = temp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1,1")
        .arg(&foreign)
        .arg("1,1")
        .args(["--", "--qdf", "--static-id", "--no-original-object-ids"])
        .arg(&qpdf_output)
        .assert()
        .success();

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1,1")
        .arg(&foreign)
        .arg("1,1")
        .args(["--", "--qdf", "--static-id", "--no-original-object-ids"])
        .arg(&flpdf_output)
        .assert()
        .success();

    assert_eq!(
        page_resource_shapes(&flpdf_output),
        page_resource_shapes(&qpdf_output),
        "multi-source page jobs must use the source preflight resource decision once"
    );
}

#[test]
fn pages_apply_generate_appearances_after_selection() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let input = temp.path().join("input.pdf");
    std::fs::write(&input, acroform_existing_nonzero_bbox_appearance_pdf()).expect("write input");

    let qpdf_output = temp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .arg(&input)
        .args([
            "--pages",
            ".",
            "1",
            "--",
            "--generate-appearances",
            "--qdf",
            "--static-id",
            "--no-original-object-ids",
        ])
        .arg(&qpdf_output)
        .assert()
        .success();

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&input)
        .args([
            "--pages",
            ".",
            "1",
            "--",
            "--generate-appearances",
            "--qdf",
            "--static-id",
            "--no-original-object-ids",
        ])
        .arg(&flpdf_output)
        .assert()
        .success();

    assert_eq!(
        std::fs::read(&flpdf_output).expect("flpdf generated output"),
        std::fs::read(&qpdf_output).expect("qpdf generated output"),
        "generated appearance content must preserve qpdf's existing /BBox origin"
    );
}

#[test]
fn pages_apply_flatten_annotations_after_selection() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat/form-fields-and-annotations.pdf");
    let input = temp.path().join("input.pdf");
    std::fs::copy(&fixture, &input).expect("copy input");

    let qpdf_output = temp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .arg(&input)
        .args(["--pages", ".", "1", "--", "--flatten-annotations=all"])
        .arg(&qpdf_output)
        .assert()
        .success();

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&input)
        .args(["--pages", ".", "1", "--", "--flatten-annotations=all"])
        .arg(&flpdf_output)
        .assert()
        .success();
}

#[test]
fn out_of_order_duplicate_selection_renames_fields_in_final_page_order() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join(MULTI_PAGE_FIXTURE);
    let source = temp.path().join("source.pdf");
    std::fs::copy(&fixture, &source).expect("copy source");

    // Page 3, then page 2, then page 3 again, then page 2 again: each
    // source page's two output occurrences are interleaved rather than
    // grouped, so the source-page-ref-keyed BTreeMap iteration this
    // regression guards against would process them out of final order.
    let qpdf_output = temp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .arg(&source)
        .args(["--pages"])
        .arg(&source)
        .arg("3")
        .arg(&source)
        .arg("2")
        .arg(&source)
        .arg("3")
        .arg(&source)
        .arg("2")
        .args(["--"])
        .arg(&qpdf_output)
        .assert()
        .success();

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&source)
        .args(["--pages"])
        .arg(&source)
        .arg("3")
        .arg(&source)
        .arg("2")
        .arg(&source)
        .arg("3")
        .arg(&source)
        .arg("2")
        .args(["--"])
        .arg(&flpdf_output)
        .assert()
        .success();

    let qpdf_json = qpdf_acroform_json(&qpdf_output);
    let flpdf_json = acroform_json(&flpdf_output);
    assert_eq!(
        observable_fields(&flpdf_json),
        observable_fields(&qpdf_json),
        "interleaved duplicate selections must rename fields in qpdf's final page order, not source-page-ref order"
    );
}

#[test]
fn foreign_page_without_acroform_does_not_create_destination_dr() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let source_fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE);
    let no_acroform_fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join(NO_ACROFORM_FIXTURE);
    let source = temp.path().join("source.pdf");
    let no_acroform = temp.path().join("no-acroform.pdf");
    std::fs::copy(&source_fixture, &source).expect("copy source");
    std::fs::copy(&no_acroform_fixture, &no_acroform).expect("copy no-AcroForm source");

    let qpdf_output = temp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .arg(&source)
        .args(["--pages"])
        .arg(&source)
        .arg("1")
        .arg(&source)
        .arg("1")
        .arg(&no_acroform)
        .arg("1")
        .args(["--"])
        .arg(&qpdf_output)
        .assert()
        .success();

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&source)
        .args(["--pages"])
        .arg(&source)
        .arg("1")
        .arg(&source)
        .arg("1")
        .arg(&no_acroform)
        .arg("1")
        .args(["--"])
        .arg(&flpdf_output)
        .assert()
        .success();

    assert_eq!(
        observable_fields(&acroform_json(&flpdf_output)),
        observable_fields(&qpdf_acroform_json(&qpdf_output)),
        "a foreign page without AcroForm must not alter field selection"
    );
    assert!(
        !acroform_has_dr(&qpdf_output),
        "qpdf has no destination /DR"
    );
    assert!(
        !acroform_has_dr(&flpdf_output),
        "flpdf must not create destination /DR for a no-AcroForm source"
    );
}

#[test]
fn repeated_foreign_no_acroform_pages_clone_each_annotation_occurrence() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = temp.path().join("primary.pdf");
    let source_fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join(NO_ACROFORM_FIXTURE);
    let source = temp.path().join("source.pdf");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/minimal.pdf"),
        &primary,
    )
    .expect("copy primary");
    std::fs::copy(&source_fixture, &source).expect("copy no-AcroForm source");

    let qpdf_output = temp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .arg(&primary)
        .args(["--pages"])
        .arg(&source)
        .arg("1,1")
        .args(["--", "--qdf", "--static-id"])
        .arg(&qpdf_output)
        .assert()
        .success();

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&primary)
        .args(["--pages"])
        .arg(&source)
        .arg("1,1")
        .args(["--", "--qdf", "--static-id"])
        .arg(&flpdf_output)
        .assert()
        .success();

    let qpdf_annots = page_annotation_object_refs(&qpdf_output);
    let flpdf_annots = page_annotation_object_refs(&flpdf_output);
    assert_eq!(qpdf_annots.len(), 2, "qpdf must emit both selected pages");
    assert_eq!(
        qpdf_annots, flpdf_annots,
        "foreign page annotation copies must match qpdf"
    );
    assert_ne!(
        qpdf_annots[0], qpdf_annots[1],
        "qpdf gives each repeated foreign page occurrence independent annotations"
    );
}

/// Build a minimal PDF from a flat list of object bodies (1-indexed from 1).
fn assemble_pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    use std::io::Write;
    let mut bytes = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for object in objects {
        offsets.push(bytes.len() as u32);
        bytes.extend_from_slice(object);
    }
    let start_xref = bytes.len();
    let _ = writeln!(&mut bytes, "xref\n0 {}", objects.len() + 1);
    bytes.extend_from_slice(b"0000000000 65535 f \n");
    for &offset in &offsets {
        let _ = writeln!(&mut bytes, "{offset:010} 00000 n ");
    }
    let _ = writeln!(
        &mut bytes,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF",
        objects.len() + 1,
        start_xref
    );
    bytes
}

/// Single-page primary with `/AcroForm << /NeedAppearances true >>` and no
/// `/Fields` key at all.
fn acroform_no_fields_array_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R \
          /AcroForm << /NeedAppearances true >> >>\nendobj\n"
            .to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\n".to_vec(),
    ])
}

/// Two-page primary: page 1 has no widgets; page 2 (never selected below)
/// carries the document's only field, "Orphan".
fn acroform_all_fields_on_page_two_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R \
          /AcroForm << /Fields [5 0 R] /NeedAppearances true >> >>\nendobj\n"
            .to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\n".to_vec(),
        b"4 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
          /Annots [5 0 R] >>\nendobj\n"
            .to_vec(),
        b"5 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx /T (Orphan) \
          /Rect [0 0 10 10] /P 4 0 R >>\nendobj\n"
            .to_vec(),
    ])
}

/// Two-page primary with `F` on the selected first page and `F+1` on the
/// unselected second page. The latter name must still reserve its slot while
/// qpdf copies a colliding field from a later input.
fn acroform_primary_with_unselected_collision_name_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm 6 0 R >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
          /Annots [5 0 R] >>\nendobj\n"
            .to_vec(),
        b"4 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
          /Annots [7 0 R] >>\nendobj\n"
            .to_vec(),
        b"5 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx /T (F) \
          /Rect [0 0 10 10] /P 3 0 R >>\nendobj\n"
            .to_vec(),
        b"6 0 obj\n<< /Fields [5 0 R 7 0 R] >>\nendobj\n".to_vec(),
        b"7 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx /T (F+1) \
          /Rect [0 0 10 10] /P 4 0 R >>\nendobj\n"
            .to_vec(),
    ])
}

/// Same shape as [`acroform_primary_with_unselected_collision_name_pdf`],
/// except the unselected field's reserved name is stored as a UTF-16BE
/// text string (`<FEFF0046002B0031>`, the BOM-prefixed encoding of `F+1`)
/// rather than a PDFDocEncoded literal. qpdf's collision index compares
/// `getUTF8Value()`-decoded names (`QPDFAcroFormDocumentHelper.cc:82-103`),
/// so this reservation must be honored identically regardless of the
/// stored string's encoding.
fn acroform_primary_with_unselected_utf16_collision_name_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm 6 0 R >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
          /Annots [5 0 R] >>\nendobj\n"
            .to_vec(),
        b"4 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
          /Annots [7 0 R] >>\nendobj\n"
            .to_vec(),
        b"5 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx /T (F) \
          /Rect [0 0 10 10] /P 3 0 R >>\nendobj\n"
            .to_vec(),
        b"6 0 obj\n<< /Fields [5 0 R 7 0 R] >>\nendobj\n".to_vec(),
        b"7 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx /T <FEFF0046002B0031> \
          /Rect [0 0 10 10] /P 4 0 R >>\nendobj\n"
            .to_vec(),
    ])
}

/// Single-page secondary whose field collides with the primary's selected
/// field and must therefore skip both primary names, `F` and `F+1`.
fn acroform_secondary_collision_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
          /Annots [4 0 R] >>\nendobj\n"
            .to_vec(),
        b"4 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx /T (F) \
          /Rect [0 0 10 10] /P 3 0 R >>\nendobj\n"
            .to_vec(),
        b"5 0 obj\n<< /Fields [4 0 R] >>\nendobj\n".to_vec(),
    ])
}

/// Single-page foreign source with a colliding `/DR/Font/F1` and a malformed
/// `/DA` token. The parser warning message is shared by qpdf's temporary
/// `/DA` stream and flpdf's document-owned content parser.
fn acroform_secondary_bad_da_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
          /Annots [4 0 R] >>\nendobj\n"
            .to_vec(),
        b"4 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx \
          /T (ForeignBadToken) /DA (/F1 18 Tf <0g 0 g) /DR 6 0 R \
          /Rect [0 0 10 10] /P 3 0 R >>\nendobj\n"
            .to_vec(),
        b"5 0 obj\n<< /Fields [4 0 R] /DR 6 0 R >>\nendobj\n".to_vec(),
        b"6 0 obj\n<< /Font << /F1 7 0 R >> >>\nendobj\n".to_vec(),
        b"7 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_vec(),
    ])
}

/// Single-page foreign source with the same `/DR/Font/F1` collision as the
/// malformed-token fixture, but whose `/DA` ends inside an open array. qpdf's
/// temporary content stream keeps the prefix and emits only its parser
/// warning, so the copied field must retain the rewritten `/F1_1` prefix.
fn acroform_secondary_eof_da_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
          /Annots [4 0 R] >>\nendobj\n"
            .to_vec(),
        b"4 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx \
          /T (ForeignEof) /DA (/F1 18 Tf [) /DR 6 0 R \
          /Rect [0 0 10 10] /P 3 0 R >>\nendobj\n"
            .to_vec(),
        b"5 0 obj\n<< /Fields [4 0 R] /DR 6 0 R >>\nendobj\n".to_vec(),
        b"6 0 obj\n<< /Font << /F1 7 0 R >> >>\nendobj\n".to_vec(),
        b"7 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_vec(),
    ])
}

/// Single-page foreign source with an appearance stream that ends inside an
/// open array. The appearance's `/Resources` collides with the primary
/// AcroForm `/DR`, forcing qpdf's ResourceReplacer path during overlay.
fn acroform_secondary_eof_appearance_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
          /Annots [4 0 R] >>\nendobj\n"
            .to_vec(),
        b"4 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx \
          /T (ForeignAppearanceEof) /DA (/F1 18 Tf) /DR 6 0 R \
          /AP << /N 8 0 R >> /Rect [0 0 10 10] /P 3 0 R >>\nendobj\n"
            .to_vec(),
        b"5 0 obj\n<< /Fields [4 0 R] /DR 6 0 R >>\nendobj\n".to_vec(),
        b"6 0 obj\n<< /Font << /F1 7 0 R >> >>\nendobj\n".to_vec(),
        b"7 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_vec(),
        b"8 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] \
          /Resources 6 0 R /Length 9 0 R >>\nstream\n/F1 18 Tf [\nendstream\nendobj\n"
            .to_vec(),
        b"9 0 obj\n11\nendobj\n".to_vec(),
    ])
}

/// Single-page foreign source with a malformed token in an appearance stream.
/// Its `/Resources` collides with the primary AcroForm `/DR`, forcing qpdf's
/// `adjustAppearanceStream` parser path and its object/stream description.
fn acroform_secondary_bad_appearance_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
          /Annots [4 0 R] >>\nendobj\n"
            .to_vec(),
        b"4 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx \
          /T (ForeignAppearanceBadToken) /DA (/F1 18 Tf) /DR 6 0 R \
          /AP << /N 8 0 R >> /Rect [0 0 10 10] /P 3 0 R >>\nendobj\n"
            .to_vec(),
        b"5 0 obj\n<< /Fields [4 0 R] /DR 6 0 R >>\nendobj\n".to_vec(),
        b"6 0 obj\n<< /Font << /F1 7 0 R >> >>\nendobj\n".to_vec(),
        b"7 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_vec(),
        b"8 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] \
          /Resources 6 0 R /Length 9 0 R >>\nstream\n/F1 18 Tf <0g 0 g\nendstream\nendobj\n"
            .to_vec(),
        b"9 0 obj\n17\nendobj\n".to_vec(),
    ])
}

/// A primary whose unselected page tree owns a direct inherited `/MediaBox`.
/// qpdf promotes that value while removing the primary page before it copies
/// the foreign occurrence (`QPDF_optimization.cc:179-190`,
/// `QPDFJob.cc:2390-2469`). The foreign field and appearance both contain an
/// unexpected array-close token so their warning stream identities expose
/// whether that primary-side allocation was accounted for.
fn acroform_primary_inherited_media_box_warning_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 612 792] >>\nendobj\n"
            .to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /Annots [4 0 R] >>\nendobj\n"
            .to_vec(),
        b"4 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx /T (ForeignBadTokens) \
          /DA (0.29803 0.29803 0.29803 rg ] /F1 12 Tf) /DR 6 0 R \
          /AP << /N 8 0 R >> /Rect [0 0 10 10] /P 3 0 R >>\nendobj\n"
            .to_vec(),
        b"5 0 obj\n<< /Fields [4 0 R] /DR 6 0 R >>\nendobj\n".to_vec(),
        b"6 0 obj\n<< /Font << /F1 7 0 R >> >>\nendobj\n".to_vec(),
        b"7 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_vec(),
        b"8 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] \
          /Resources 6 0 R /Length 9 >>\nstream\n]\n/Tx BMC\nEMC\nendstream\nendobj\n"
            .to_vec(),
    ])
}

fn unexpected_array_close_warnings(stderr: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(stderr)
        .lines()
        .filter(|line| line.contains("unexpected array close token as null"))
        .map(str::to_owned)
        .collect()
}

/// Single-page foreign source with a valid appearance stream whose local
/// `/Resources/Font/F1` collides with the primary AcroForm `/DR`. This drives
/// qpdf's normal `adjustAppearanceStream` ResourceReplacer path without a
/// parser-warning fallback.
fn acroform_secondary_appearance_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
          /Annots [4 0 R] >>\nendobj\n"
            .to_vec(),
        b"4 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx \
          /T (ForeignAppearance) /DA (/F1 18 Tf) /DR 6 0 R \
          /AP << /N 8 0 R >> /Rect [0 0 10 10] /P 3 0 R >>\nendobj\n"
            .to_vec(),
        b"5 0 obj\n<< /Fields [4 0 R] /DR 6 0 R >>\nendobj\n".to_vec(),
        b"6 0 obj\n<< /Font << /F1 7 0 R >> >>\nendobj\n".to_vec(),
        b"7 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_vec(),
        b"8 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] \
          /Resources 6 0 R /Length 9 0 R >>\nstream\n/F1 18 Tf\nendstream\nendobj\n"
            .to_vec(),
        b"9 0 obj\n10\nendobj\n".to_vec(),
    ])
}

/// One-page AcroForm source used to compare qpdf's lazy foreign-field setup
/// when the primary input is `--empty`.
fn acroform_need_appearances_source_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
          /Annots [4 0 R] >>\nendobj\n"
            .to_vec(),
        b"4 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx /T (f1) \
          /DA (/Helv 12 Tf 0 g) /DR 6 0 R /Rect [0 0 100 20] \
          /P 3 0 R >>\nendobj\n"
            .to_vec(),
        b"5 0 obj\n<< /Fields [4 0 R] /NeedAppearances true \
          /DR 6 0 R /DA (/Helv 0 Tf 0 g) >>\nendobj\n"
            .to_vec(),
        b"6 0 obj\n<< /Font << /Helv 7 0 R >> >>\nendobj\n".to_vec(),
        b"7 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_vec(),
    ])
}

/// Single-page primary with a distinct `/DR/Font/F1`, so the malformed foreign
/// source above necessarily receives a resource rename during the page copy.
fn acroform_primary_with_dr_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
          /Annots [4 0 R] >>\nendobj\n"
            .to_vec(),
        b"4 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx \
          /T (Primary) /DA (/F1 12 Tf) /DR 6 0 R \
          /Rect [0 0 10 10] /P 3 0 R >>\nendobj\n"
            .to_vec(),
        b"5 0 obj\n<< /Fields [4 0 R] /DR 6 0 R >>\nendobj\n".to_vec(),
        b"6 0 obj\n<< /Font << /F1 7 0 R >> >>\nendobj\n".to_vec(),
        b"7 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>\nendobj\n".to_vec(),
    ])
}

fn parser_warning_line(stderr: &[u8]) -> String {
    String::from_utf8_lossy(stderr)
        .lines()
        .find(|line| line.contains("invalid character (g) in hexstring"))
        .expect("the command must report the malformed token")
        .to_owned()
}

fn normalized_parser_warning_line(stderr: &[u8]) -> String {
    let line = parser_warning_line(stderr);
    let tokens: Vec<_> = line.split_whitespace().collect();
    assert!(
        tokens.len() >= 8,
        "parser warning has an object description: {line}"
    );
    assert_eq!(tokens[0], "WARNING:", "parser warning prefix: {line}");
    assert_eq!(
        tokens[1], "object",
        "parser warning object description: {line}"
    );
    assert_eq!(
        tokens[4], "stream",
        "parser warning stream description: {line}"
    );
    assert_eq!(
        tokens[2], tokens[5],
        "object and stream numbers must match: {line}"
    );
    assert_eq!(
        tokens[3], tokens[6],
        "object and stream generations must match: {line}"
    );
    format!("WARNING: object N G stream N G {}", tokens[7..].join(" "))
}

/// Unrelated single-page source with no AcroForm at all.
fn plain_page_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\n".to_vec(),
    ])
}

/// Two-page primary with an inline/direct `/AcroForm` dictionary. Its field is
/// on selected page 1 so qpdf must mutate the existing direct dictionary
/// rather than replace it with an indirect object.
fn acroform_inline_primary_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R \
          /AcroForm << /Fields [5 0 R] /NeedAppearances true >> >>\nendobj\n"
            .to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
          /Annots [5 0 R] >>\nendobj\n"
            .to_vec(),
        b"4 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\n".to_vec(),
        b"5 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx /T (Inline) \
          /Rect [0 0 10 10] /P 3 0 R >>\nendobj\n"
            .to_vec(),
    ])
}

/// Inline primary AcroForm with a document-level resource dictionary. The
/// selected page comes only from the foreign spelling of the same file, so
/// qpdf must retain this direct primary AcroForm as the base while replacing
/// its final `/Fields` array with the copied foreign field.
fn acroform_inline_primary_with_dr_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /DR 5 0 R /NeedAppearances true >> >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>\nendobj\n".to_vec(),
        b"4 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx /T (ForeignOnly) /DA (/F1 12 Tf) /Rect [0 0 100 20] /P 3 0 R >>\nendobj\n".to_vec(),
        b"5 0 obj\n<< /Font << /F1 6 0 R >> >>\nendobj\n".to_vec(),
        b"6 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_vec(),
    ])
}

/// A text widget whose existing normal appearance has a non-zero lower-left
/// `/BBox`. qpdf lays out generated text in that coordinate system instead of
/// silently treating the box as `[0 0 width height]`.
fn acroform_existing_nonzero_bbox_appearance_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /NeedAppearances true /DR 5 0 R >> >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>\nendobj\n".to_vec(),
        b"4 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx /T (NonzeroBBox) /V (Value) /DA (/F1 18 Tf) /AP << /N 7 0 R >> /Rect [0 0 118.8 14.148] /P 3 0 R >>\nendobj\n".to_vec(),
        b"5 0 obj\n<< /Font << /F1 6 0 R >> >>\nendobj\n".to_vec(),
        b"6 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_vec(),
        b"7 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 -2.826 118.8 11.322] /Resources 5 0 R /Length 8 0 R >>\nstream\n/Tx BMC\nq Q\nEMC\nendstream\nendobj\n".to_vec(),
        b"8 0 obj\n16\nendobj\n".to_vec(),
    ])
}

/// Primary AcroForm with `/DR` but without `/Fields`. qpdf leaves that
/// dictionary shape unchanged when no field is added by the page selection.
fn acroform_without_fields_array_with_dr_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm << /DR 5 0 R /NeedAppearances true >> >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\n".to_vec(),
        b"4 0 obj\n<<>>\nendobj\n".to_vec(),
        b"5 0 obj\n<< /Font << /F1 6 0 R >> >>\nendobj\n".to_vec(),
        b"6 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_vec(),
    ])
}

/// Primary AcroForm whose original `/Fields` array is indirect. qpdf creates
/// the filtered replacement array with the same indirect representation.
fn acroform_with_indirect_fields_array_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields 5 0 R >> >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>\nendobj\n".to_vec(),
        b"4 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx /T (IndirectFields) /Rect [0 0 10 10] /P 3 0 R >>\nendobj\n".to_vec(),
        b"5 0 obj\n[4 0 R]\nendobj\n".to_vec(),
    ])
}

/// qpdf keeps the primary Catalog's direct AcroForm and its `/DR` base alive
/// until after every foreign `fixCopiedAnnotations` event, even when no page
/// from the primary itself was selected (`QPDFJob.cc:2462-2632`).
#[test]
fn foreign_only_page_selection_keeps_primary_inline_acroform_base() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = temp.path().join("primary.pdf");
    let foreign = temp.path().join("foreign.pdf");
    std::fs::write(&primary, acroform_inline_primary_with_dr_pdf()).expect("write primary");
    std::fs::write(&foreign, acroform_inline_primary_with_dr_pdf()).expect("write foreign");

    let qpdf_output = temp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .arg(&primary)
        .args(["--pages"])
        .arg(&foreign)
        .arg("1")
        .args(["--", "--qdf", "--static-id", "--no-original-object-ids"])
        .arg(&qpdf_output)
        .assert()
        .success();

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&primary)
        .args(["--pages"])
        .arg(&foreign)
        .arg("1")
        .args(["--", "--qdf", "--static-id", "--no-original-object-ids"])
        .arg(&flpdf_output)
        .assert()
        .success();

    assert!(acroform_is_direct(&qpdf_output));
    assert!(
        acroform_is_direct(&flpdf_output),
        "foreign replay must mutate the direct primary AcroForm instead of creating a new indirect one"
    );
    assert_eq!(
        observable_fields(&acroform_json(&flpdf_output)),
        observable_fields(&qpdf_acroform_json(&qpdf_output)),
        "foreign field replay must use the primary AcroForm field/resource base"
    );
}

/// One-page primary whose original indirect widget is attached to page 1 but
/// carries a dangling `/P`. qpdf does not run `fixCopiedAnnotations` for the
/// first primary occurrence (`QPDFJob.cc:2517-2585`), so the dangling page
/// reference resolves to null and the writer omits the key. A generic repair
/// based on widget indirectness changes the observable result.
fn acroform_original_indirect_widget_with_dangling_page_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm 6 0 R >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>\nendobj\n".to_vec(),
        b"4 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx /T (Malformed) /Rect [0 0 10 10] /P 99 0 R >>\nendobj\n".to_vec(),
        b"5 0 obj\n<< >>\nendobj\n".to_vec(),
        b"6 0 obj\n<< /Fields [4 0 R] >>\nendobj\n".to_vec(),
    ])
}

fn acroform_is_direct(path: &Path) -> bool {
    let text = qdf(path);
    let marker_at = text.find("/AcroForm").expect("catalog AcroForm");
    text[marker_at + "/AcroForm".len()..]
        .trim_start()
        .starts_with("<<")
}

fn acroform_object(path: &Path) -> String {
    let text = qdf(path);
    let marker_at = text.find("/AcroForm").expect("catalog AcroForm");
    let after_marker = text[marker_at + "/AcroForm".len()..].trim_start();
    let object_start = if after_marker.starts_with("<<") {
        marker_at
    } else {
        let mut parts = after_marker.split_whitespace();
        let number = parts.next().expect("AcroForm object number");
        let generation = parts.next().expect("AcroForm generation");
        text.find(&format!("\n{number} {generation} obj"))
            .expect("AcroForm object")
    };
    let end = text[object_start..]
        .find("endobj")
        .map(|offset| object_start + offset)
        .expect("AcroForm object end");
    text[object_start..end].to_owned()
}

fn acroform_has_fields_key(path: &Path) -> bool {
    acroform_object(path).contains("/Fields")
}

fn acroform_fields_are_direct(path: &Path) -> bool {
    let object = acroform_object(path);
    let marker_at = object.find("/Fields").expect("AcroForm Fields");
    object[marker_at + "/Fields".len()..]
        .trim_start()
        .starts_with('[')
}

/// qpdf only rebuilds `/AcroForm /Fields` when the primary's *original*
/// `/Fields` resolved to an array (`QPDFJob.cc:2609-2610`,
/// `hasAcroForm() && fields.isArray()`). An `/AcroForm` with no `/Fields` at
/// all (only `/NeedAppearances` here) must survive a multi-source `--pages`
/// merge untouched, even though the merge's page-selection rebuild pass now
/// runs.
#[test]
fn acroform_without_fields_array_survives_a_multi_source_merge() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = temp.path().join("primary.pdf");
    let secondary = temp.path().join("secondary.pdf");
    std::fs::write(&primary, acroform_no_fields_array_pdf()).expect("write primary");
    std::fs::write(&secondary, plain_page_pdf()).expect("write secondary");

    let qpdf_output = temp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1")
        .arg(&secondary)
        .arg("1")
        .args(["--"])
        .arg(&qpdf_output)
        .assert()
        .success();

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1")
        .arg(&secondary)
        .arg("1")
        .args(["--"])
        .arg(&flpdf_output)
        .assert()
        .success();

    let qpdf_json = qpdf_acroform_json(&qpdf_output);
    let flpdf_json = acroform_json(&flpdf_output);
    assert_eq!(
        qpdf_json["acroform"]["hasacroform"], true,
        "qpdf must keep the fields-less AcroForm"
    );
    assert_eq!(
        flpdf_json["acroform"]["hasacroform"], qpdf_json["acroform"]["hasacroform"],
        "flpdf must not drop an AcroForm that never had a /Fields array"
    );
    assert_eq!(
        flpdf_json["acroform"]["needappearances"], qpdf_json["acroform"]["needappearances"],
        "/NeedAppearances must survive alongside the rest of the AcroForm dict"
    );
}

/// qpdf does not synthesize `/Fields []` merely because the primary AcroForm
/// carries `/DR`; the final field-array gate is based on the original key.
#[test]
fn acroform_without_fields_array_does_not_gain_an_empty_fields_key() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = temp.path().join("primary.pdf");
    let secondary = temp.path().join("secondary.pdf");
    std::fs::write(&primary, acroform_without_fields_array_with_dr_pdf()).expect("write primary");
    std::fs::write(&secondary, plain_page_pdf()).expect("write secondary");

    let qpdf_output = temp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1")
        .arg(&secondary)
        .arg("1")
        .args(["--", "--qdf", "--static-id", "--no-original-object-ids"])
        .arg(&qpdf_output)
        .assert()
        .success();

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1")
        .arg(&secondary)
        .arg("1")
        .args(["--", "--qdf", "--static-id", "--no-original-object-ids"])
        .arg(&flpdf_output)
        .assert()
        .success();

    let qpdf_json = qpdf_acroform_json(&qpdf_output);
    let flpdf_json = acroform_json(&flpdf_output);
    assert_eq!(qpdf_json["acroform"]["hasacroform"], true);
    assert_eq!(
        flpdf_json["acroform"]["hasacroform"], qpdf_json["acroform"]["hasacroform"],
        "flpdf must retain the primary AcroForm when qpdf leaves it present"
    );
    assert!(!acroform_has_fields_key(&qpdf_output));
    assert_eq!(
        acroform_has_fields_key(&flpdf_output),
        acroform_has_fields_key(&qpdf_output),
        "flpdf must not add an empty /Fields key when qpdf leaves it absent"
    );
}

/// qpdf preserves an indirect original `/Fields` container when it installs
/// the filtered field array (`QPDFJob.cc:2615-2618`).
#[test]
fn acroform_indirect_fields_array_stays_indirect_after_page_selection() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = temp.path().join("primary.pdf");
    let secondary = temp.path().join("secondary.pdf");
    std::fs::write(&primary, acroform_with_indirect_fields_array_pdf()).expect("write primary");
    std::fs::write(&secondary, plain_page_pdf()).expect("write secondary");

    let qpdf_output = temp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1")
        .arg(&secondary)
        .arg("1")
        .args(["--", "--qdf", "--static-id", "--no-original-object-ids"])
        .arg(&qpdf_output)
        .assert()
        .success();

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1")
        .arg(&secondary)
        .arg("1")
        .args(["--", "--qdf", "--static-id", "--no-original-object-ids"])
        .arg(&flpdf_output)
        .assert()
        .success();

    assert!(!acroform_fields_are_direct(&qpdf_output));
    assert_eq!(
        acroform_fields_are_direct(&flpdf_output),
        acroform_fields_are_direct(&qpdf_output),
        "flpdf must preserve qpdf's indirect /Fields replacement"
    );
}

/// qpdf removes `/AcroForm` entirely once the filtered field count reaches
/// zero (`QPDFJob.cc:2626-2629`). When the primary's only field lives on a
/// page that is not selected, a multi-source `--pages` merge must drop
/// `/AcroForm`, matching the single-source extraction path.
#[test]
fn acroform_with_all_fields_on_unselected_pages_is_removed_in_a_multi_source_merge() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = temp.path().join("primary.pdf");
    let secondary = temp.path().join("secondary.pdf");
    std::fs::write(&primary, acroform_all_fields_on_page_two_pdf()).expect("write primary");
    std::fs::write(&secondary, plain_page_pdf()).expect("write secondary");

    let qpdf_output = temp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1") // only page 1; page 2's "Orphan" field is dropped
        .arg(&secondary)
        .arg("1")
        .args(["--"])
        .arg(&qpdf_output)
        .assert()
        .success();

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1")
        .arg(&secondary)
        .arg("1")
        .args(["--"])
        .arg(&flpdf_output)
        .assert()
        .success();

    let qpdf_json = qpdf_acroform_json(&qpdf_output);
    let flpdf_json = acroform_json(&flpdf_output);
    assert_eq!(
        qpdf_json["acroform"]["hasacroform"], false,
        "qpdf drops an AcroForm whose only field's page was not selected"
    );
    assert_eq!(
        flpdf_json["acroform"]["hasacroform"], qpdf_json["acroform"]["hasacroform"],
        "flpdf must also drop the AcroForm rather than leaving an empty /Fields"
    );
}

/// qpdf filters `/AcroForm /Fields` against the fields reached from each
/// selected page's Widgets, then removes `/AcroForm` when the filtered array
/// is empty (`QPDFJob.cc:2599-2629`). The fixture has an empty `/Fields` array
/// and an orphan signature Widget on its only page; selecting that page in
/// two occurrences must still remove the empty form from the final Catalog.
#[test]
fn repeated_page_specs_remove_an_orphan_widget_acroform_like_qpdf() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let input = Path::new(ORPHAN_WIDGET_FIXTURE);
    let temp = tempfile::tempdir().expect("temporary directory");
    let qpdf_output = temp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .args(["--static-id"])
        .arg(input)
        .args(["--pages", ".", "1", ".", "1", "--"])
        .arg(&qpdf_output)
        .assert()
        .success();

    let flpdf_output = temp.path().join("flpdf.pdf");
    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--static-id"])
        .arg(input)
        .args(["--pages", ".", "1", ".", "1", "--"])
        .arg(&flpdf_output)
        .output()
        .expect("flpdf should spawn");
    assert!(
        flpdf.status.success() || flpdf.status.code() == Some(3),
        "flpdf page selection failed: {}",
        String::from_utf8_lossy(&flpdf.stderr)
    );

    let qpdf_qdf = qdf(&qpdf_output);
    let flpdf_qdf = qdf(&flpdf_output);
    assert!(
        !qpdf_qdf.contains("/AcroForm"),
        "the qpdf oracle removes the empty AcroForm"
    );
    assert!(
        !flpdf_qdf.contains("/AcroForm"),
        "flpdf must remove the empty AcroForm from the Catalog"
    );
    // The copied widget's /P now follows qpdf 12.4.3, so the bytes are
    // compared with its output (`tests/fixtures/qpdf12-annot`).
    assert_eq!(
        std::fs::read(&flpdf_output).expect("read flpdf output"),
        std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures/qpdf12-annot/orphan-widget-repeat.out.pdf")
        )
        .expect("read qpdf 12.4.3 output"),
        "repeated-page output must remain byte-identical to qpdf 12.4.3"
    );
}

/// qpdf keeps all primary field names in its collision index until the final
/// unselected-page cleanup (`QPDFJob.cc:2516-2521,2600-2629`). Therefore a
/// later `F` must become `F+2` when the primary's unselected field is already
/// named `F+1`, even though that primary field is absent from the output.
#[test]
fn unselected_primary_field_names_reserve_later_collision_suffixes() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = temp.path().join("primary.pdf");
    let secondary = temp.path().join("secondary.pdf");
    std::fs::write(
        &primary,
        acroform_primary_with_unselected_collision_name_pdf(),
    )
    .expect("write primary");
    std::fs::write(&secondary, acroform_secondary_collision_pdf()).expect("write secondary");

    let qpdf_output = temp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1")
        .arg(&secondary)
        .arg("1")
        .args(["--"])
        .arg(&qpdf_output)
        .assert()
        .success();

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1")
        .arg(&secondary)
        .arg("1")
        .args(["--"])
        .arg(&flpdf_output)
        .assert()
        .success();

    let qpdf_fields = observable_fields(&qpdf_acroform_json(&qpdf_output));
    let flpdf_fields = observable_fields(&acroform_json(&flpdf_output));
    assert_eq!(
        qpdf_fields,
        vec![
            serde_json::json!({"partialname": "F", "pageposfrom1": 1}),
            serde_json::json!({"partialname": "F+2", "pageposfrom1": 2}),
        ],
        "qpdf reserves the unselected primary field name"
    );
    assert_eq!(
        flpdf_fields, qpdf_fields,
        "flpdf must reserve every primary original field name before renaming foreign fields"
    );
}

/// The primary page-removal allocation must be visible before qpdf creates
/// temporary `/DA` and copied-appearance streams for a foreign occurrence.
#[test]
fn inherited_primary_page_tree_allocation_preserves_foreign_warning_ids() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = temp.path().join("primary.pdf");
    let foreign = temp.path().join("foreign.pdf");
    let bytes = acroform_primary_inherited_media_box_warning_pdf();
    std::fs::write(&primary, &bytes).expect("write primary");
    std::fs::write(&foreign, bytes).expect("write foreign");

    let qpdf_output = temp.path().join("qpdf.pdf");
    let qpdf = Shell::new(QPDF)
        .arg(&primary)
        .args(["--pages"])
        .arg(&foreign)
        .arg("1")
        .args(["--", "--static-id", "--stream-data=uncompress"])
        .arg(&qpdf_output)
        .output()
        .expect("qpdf should spawn");
    assert_eq!(qpdf.status.code(), Some(3), "qpdf stderr: {:?}", qpdf);

    let flpdf_output = temp.path().join("flpdf.pdf");
    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&primary)
        .args(["--pages"])
        .arg(&foreign)
        .arg("1")
        .args(["--", "--static-id", "--stream-data=uncompress"])
        .arg(&flpdf_output)
        .output()
        .expect("flpdf should spawn");

    assert_eq!(flpdf.status.code(), qpdf.status.code());
    let qpdf_warnings = unexpected_array_close_warnings(&qpdf.stderr);
    let flpdf_warnings = unexpected_array_close_warnings(&flpdf.stderr);
    assert_eq!(qpdf_warnings.len(), 2, "qpdf stderr: {:?}", qpdf);
    assert_eq!(
        flpdf_warnings, qpdf_warnings,
        "warning identities must match"
    );
    assert_eq!(
        std::fs::read(&flpdf_output).expect("flpdf output"),
        std::fs::read(&qpdf_output).expect("qpdf output"),
        "qpdf and flpdf must preserve the same malformed output",
    );
}

/// qpdf parses foreign `/DA` through a temporary stream, so the complete
/// parser warning includes that stream's object description.
#[test]
fn malformed_foreign_default_appearance_parser_warning_matches_qpdf() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = temp.path().join("primary.pdf");
    let secondary = temp.path().join("bad-da-source.pdf");
    std::fs::write(&primary, acroform_primary_with_dr_pdf()).expect("write primary");
    std::fs::write(&secondary, acroform_secondary_bad_da_pdf()).expect("write bad /DA source");

    let qpdf_output = temp.path().join("qpdf.pdf");
    let qpdf = Shell::new(QPDF)
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1")
        .arg(&secondary)
        .arg("1")
        .args(["--", "--static-id", "--stream-data=uncompress"])
        .arg(&qpdf_output)
        .output()
        .expect("qpdf should spawn");
    assert_eq!(qpdf.status.code(), Some(3), "qpdf stderr: {:?}", qpdf);

    let flpdf_output = temp.path().join("flpdf.pdf");
    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1")
        .arg(&secondary)
        .arg("1")
        .args(["--", "--static-id", "--stream-data=uncompress"])
        .arg(&flpdf_output)
        .output()
        .expect("flpdf should spawn");

    assert_eq!(
        flpdf.status.code(),
        qpdf.status.code(),
        "foreign /DA parser warning must keep qpdf's warning exit status; flpdf stderr: {}",
        String::from_utf8_lossy(&flpdf.stderr)
    );
    assert_eq!(
        normalized_parser_warning_line(&flpdf.stderr),
        normalized_parser_warning_line(&qpdf.stderr),
        "foreign /DA parser warning line must match qpdf",
    );
    assert_eq!(
        std::fs::read(&flpdf_output).expect("flpdf output"),
        std::fs::read(&qpdf_output).expect("qpdf output"),
        "qpdf and flpdf must preserve the same malformed /DA output",
    );
}

#[test]
fn malformed_foreign_appearance_parser_warning_matches_qpdf() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat/fxo-red-with-existing-acroform-dr.pdf");
    let secondary = temp.path().join("bad-appearance-source.pdf");
    std::fs::write(&secondary, acroform_secondary_bad_appearance_pdf())
        .expect("write bad appearance source");

    let qpdf_output = temp.path().join("qpdf.pdf");
    let qpdf = Shell::new(QPDF)
        .arg(&primary)
        .arg("--overlay")
        .arg(&secondary)
        .arg("--to=1")
        .args(["--", "--static-id", "--stream-data=uncompress"])
        .arg(&qpdf_output)
        .output()
        .expect("qpdf should spawn");
    assert_eq!(qpdf.status.code(), Some(3), "qpdf stderr: {:?}", qpdf);

    let flpdf_output = temp.path().join("flpdf.pdf");
    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&primary)
        .arg("--overlay")
        .arg(&secondary)
        .arg("--to=1")
        .args(["--", "--static-id", "--stream-data=uncompress"])
        .arg(&flpdf_output)
        .output()
        .expect("flpdf should spawn");

    assert_eq!(
        flpdf.status.code(),
        qpdf.status.code(),
        "foreign appearance parser warning must keep qpdf's warning exit status; flpdf stderr: {}",
        String::from_utf8_lossy(&flpdf.stderr)
    );
    assert_eq!(
        normalized_parser_warning_line(&flpdf.stderr),
        normalized_parser_warning_line(&qpdf.stderr),
        "foreign appearance parser warning line must match qpdf",
    );
    assert_eq!(
        std::fs::read(&flpdf_output).expect("flpdf output"),
        std::fs::read(&qpdf_output).expect("qpdf output"),
        "qpdf and flpdf must preserve the same malformed appearance output",
    );
}

#[test]
fn foreign_appearance_resource_replacer_matches_qpdf() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = temp.path().join("primary.pdf");
    std::fs::write(&primary, acroform_primary_with_dr_pdf()).expect("write primary");
    let secondary = temp.path().join("appearance-source.pdf");
    std::fs::write(&secondary, acroform_secondary_appearance_pdf())
        .expect("write appearance source");

    let cases: &[(&str, &[&str])] = &[
        ("normal", &["--static-id", "--stream-data=uncompress"]),
        (
            "qdf",
            &[
                "--static-id",
                "--qdf",
                "--object-streams=disable",
                "--stream-data=uncompress",
            ],
        ),
    ];
    for (label, options) in cases {
        let qpdf_output = temp.path().join(format!("qpdf-{label}.pdf"));
        Shell::new(QPDF)
            .arg(&primary)
            .arg("--overlay")
            .arg(&secondary)
            .arg("--to=1")
            .arg("--")
            .args(*options)
            .arg(&qpdf_output)
            .assert()
            .success();

        let flpdf_output = temp.path().join(format!("flpdf-{label}.pdf"));
        Command::cargo_bin("flpdf")
            .unwrap()
            .arg(&primary)
            .arg("--overlay")
            .arg(&secondary)
            .arg("--to=1")
            .arg("--")
            .args(*options)
            .arg(&flpdf_output)
            .assert()
            .success();

        assert_eq!(
            std::fs::read(&flpdf_output).expect("flpdf output"),
            std::fs::read(&qpdf_output).expect("qpdf output"),
            "valid foreign appearance resource replacement must be byte-identical to qpdf in {label} mode"
        );
    }

    let qpdf_linearized = temp.path().join("qpdf-linearized.pdf");
    Shell::new(QPDF)
        .args(["--static-id", "--stream-data=uncompress", "--linearize"])
        .arg(temp.path().join("qpdf-normal.pdf"))
        .arg(&qpdf_linearized)
        .assert()
        .success();

    let flpdf_linearized = temp.path().join("flpdf-linearized.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--static-id", "--stream-data=uncompress", "--linearize"])
        .arg(temp.path().join("flpdf-normal.pdf"))
        .arg(&flpdf_linearized)
        .assert()
        .success();

    assert_eq!(
        std::fs::read(&flpdf_linearized).expect("flpdf linearized output"),
        std::fs::read(&qpdf_linearized).expect("qpdf linearized output"),
        "linearizing the qpdf-matched appearance output must remain byte-identical"
    );
}

#[test]
fn truncated_foreign_default_appearance_rewrites_prefix_like_qpdf() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = temp.path().join("primary.pdf");
    let secondary = temp.path().join("eof-da-source.pdf");
    std::fs::write(&primary, acroform_primary_with_dr_pdf()).expect("write primary");
    std::fs::write(&secondary, acroform_secondary_eof_da_pdf()).expect("write EOF /DA source");

    let qpdf_output = temp.path().join("qpdf.pdf");
    let qpdf = Shell::new(QPDF)
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1")
        .arg(&secondary)
        .arg("1")
        .args(["--", "--static-id", "--stream-data=uncompress"])
        .arg(&qpdf_output)
        .output()
        .expect("qpdf should spawn");
    assert_eq!(qpdf.status.code(), Some(3), "qpdf stderr: {:?}", qpdf);

    let flpdf_output = temp.path().join("flpdf.pdf");
    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1")
        .arg(&secondary)
        .arg("1")
        .args(["--", "--static-id", "--stream-data=uncompress"])
        .arg(&flpdf_output)
        .output()
        .expect("flpdf should spawn");

    assert_eq!(
        flpdf.status.code(),
        qpdf.status.code(),
        "truncated /DA must retain qpdf's warning-only exit status; flpdf stderr: {}",
        String::from_utf8_lossy(&flpdf.stderr)
    );
    assert!(
        flpdf
            .stderr
            .windows(b"parse error while reading object".len())
            .any(|window| window == b"parse error while reading object"),
        "flpdf must emit qpdf's container EOF warning: {}",
        String::from_utf8_lossy(&flpdf.stderr)
    );
    assert_eq!(
        std::fs::read(&flpdf_output).expect("flpdf output"),
        std::fs::read(&qpdf_output).expect("qpdf output"),
        "qpdf and flpdf must rewrite the same truncated /DA prefix",
    );
}

#[test]
fn truncated_foreign_appearance_rewrites_prefix_like_qpdf() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/compat/fxo-red-with-existing-acroform-dr.pdf");
    let secondary = temp.path().join("eof-appearance-source.pdf");
    std::fs::write(&secondary, acroform_secondary_eof_appearance_pdf())
        .expect("write EOF appearance source");

    let qpdf_output = temp.path().join("qpdf.pdf");
    let qpdf = Shell::new(QPDF)
        .arg(&primary)
        .arg("--overlay")
        .arg(&secondary)
        .arg("--to=1")
        .args(["--", "--static-id", "--stream-data=uncompress"])
        .arg(&qpdf_output)
        .output()
        .expect("qpdf should spawn");
    assert_eq!(qpdf.status.code(), Some(3), "qpdf stderr: {:?}", qpdf);

    let flpdf_output = temp.path().join("flpdf.pdf");
    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&primary)
        .arg("--overlay")
        .arg(&secondary)
        .arg("--to=1")
        .args(["--", "--static-id", "--stream-data=uncompress"])
        .arg(&flpdf_output)
        .output()
        .expect("flpdf should spawn");

    assert_eq!(
        flpdf.status.code(),
        qpdf.status.code(),
        "truncated appearance must retain qpdf's warning-only exit status; flpdf stderr: {}",
        String::from_utf8_lossy(&flpdf.stderr)
    );
    assert!(
        flpdf
            .stderr
            .windows(b"parse error while reading object".len())
            .any(|window| window == b"parse error while reading object"),
        "flpdf must emit qpdf's appearance parser warning: {}",
        String::from_utf8_lossy(&flpdf.stderr)
    );
    assert_eq!(
        std::fs::read(&flpdf_output).expect("flpdf output"),
        std::fs::read(&qpdf_output).expect("qpdf output"),
        "qpdf and flpdf must rewrite the same truncated appearance prefix",
    );
}

/// qpdf's empty primary lazily creates the destination AcroForm at the first
/// foreign field-copy event. It keeps the source field name and propagates the
/// source `/NeedAppearances` marker/default resources before the final write.
#[test]
fn empty_primary_pages_preserves_foreign_acroform_defaults_and_field_name() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let source = temp.path().join("acroform-source.pdf");
    std::fs::write(&source, acroform_need_appearances_source_pdf()).expect("write AcroForm source");

    let qpdf_output = temp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .args(["--empty", "--pages"])
        .arg(&source)
        .arg("1")
        .args(["--", "--static-id", "--stream-data=uncompress"])
        .arg(&qpdf_output)
        .assert()
        .success();

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--empty", "--pages"])
        .arg(&source)
        .arg("1")
        .args(["--", "--static-id", "--stream-data=uncompress"])
        .arg(&flpdf_output)
        .assert()
        .success();

    let qpdf_bytes = std::fs::read(&qpdf_output).expect("qpdf output");
    let flpdf_bytes = std::fs::read(&flpdf_output).expect("flpdf output");
    assert_eq!(
        flpdf_bytes, qpdf_bytes,
        "empty-primary AcroForm page copy must be byte-identical to qpdf"
    );
    let qdf = qdf(&qpdf_output);
    assert!(qdf.contains("/NeedAppearances true"));
    assert!(qdf.contains("/T (f1)"));
}

/// Same scenario as
/// [`unselected_primary_field_names_reserve_later_collision_suffixes`], but
/// the unselected primary field's reserved name (`F+1`) is stored as a
/// UTF-16BE text string rather than a PDFDocEncoded literal. Comparing raw
/// stored bytes (instead of qpdf's `getUTF8Value()`-decoded comparison)
/// would fail to recognize the ASCII candidate `F+1` as already reserved
/// and collide with it, choosing `F+1` instead of qpdf's `F+2`.
#[test]
fn unselected_primary_field_names_reserve_suffixes_regardless_of_string_encoding() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = temp.path().join("primary.pdf");
    let secondary = temp.path().join("secondary.pdf");
    std::fs::write(
        &primary,
        acroform_primary_with_unselected_utf16_collision_name_pdf(),
    )
    .expect("write primary");
    std::fs::write(&secondary, acroform_secondary_collision_pdf()).expect("write secondary");

    let qpdf_output = temp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1")
        .arg(&secondary)
        .arg("1")
        .args(["--"])
        .arg(&qpdf_output)
        .assert()
        .success();

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1")
        .arg(&secondary)
        .arg("1")
        .args(["--"])
        .arg(&flpdf_output)
        .assert()
        .success();

    let qpdf_fields = observable_fields(&qpdf_acroform_json(&qpdf_output));
    let flpdf_fields = observable_fields(&acroform_json(&flpdf_output));
    assert_eq!(
        qpdf_fields,
        vec![
            serde_json::json!({"partialname": "F", "pageposfrom1": 1}),
            serde_json::json!({"partialname": "F+2", "pageposfrom1": 2}),
        ],
        "qpdf reserves the unselected primary field name regardless of its string encoding"
    );
    assert_eq!(
        flpdf_fields, qpdf_fields,
        "flpdf must decode /T before comparing collision candidates against reserved names"
    );
}

/// qpdf's `getOrCreateAcroForm` returns an existing direct dictionary and
/// mutates it in place (`QPDFAcroFormDocumentHelper.cc:38-59`). A page merge
/// must therefore keep an inline primary `/AcroForm` direct after rebuilding
/// its fields instead of routing it through the legacy indirect-ref helper.
#[test]
fn inline_primary_acroform_stays_direct_after_pages_merge() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = temp.path().join("primary.pdf");
    let secondary = temp.path().join("secondary.pdf");
    std::fs::write(&primary, acroform_inline_primary_pdf()).expect("write primary");
    std::fs::write(&secondary, plain_page_pdf()).expect("write secondary");

    let qpdf_output = temp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1")
        .arg(&secondary)
        .arg("1")
        .args(["--"])
        .arg(&qpdf_output)
        .assert()
        .success();

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1")
        .arg(&secondary)
        .arg("1")
        .args(["--"])
        .arg(&flpdf_output)
        .assert()
        .success();

    assert!(
        acroform_is_direct(&qpdf_output),
        "qpdf keeps the primary inline AcroForm direct"
    );
    assert!(
        acroform_is_direct(&flpdf_output),
        "flpdf must preserve the primary inline AcroForm representation"
    );
    assert_eq!(
        observable_fields(&acroform_json(&flpdf_output)),
        observable_fields(&qpdf_acroform_json(&qpdf_output)),
        "preserving directness must not change the merged field contents"
    );
}

/// qpdf does not infer copy provenance from the widget's indirectness. An
/// original widget with a dangling `/P` is not passed through
/// `fixCopiedAnnotations`; qpdf nulls the dangling reference during the page
/// operation and its writer omits the `/P` key. flpdf must not repair it to the
/// page that currently contains the annotation merely because the widget is
/// indirect.
#[test]
fn original_indirect_widget_dangling_page_is_not_repaired() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = temp.path().join("primary.pdf");
    std::fs::write(
        &primary,
        acroform_original_indirect_widget_with_dangling_page_pdf(),
    )
    .expect("write primary");

    let qpdf_output = temp.path().join("qpdf.pdf");
    let qpdf = Shell::new(QPDF)
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1")
        .args(["--"])
        .arg(&qpdf_output)
        .output()
        .expect("qpdf should spawn");
    assert!(
        qpdf.status.success() || qpdf.status.code() == Some(3),
        "qpdf page operation failed: {}",
        String::from_utf8_lossy(&qpdf.stderr)
    );

    let flpdf_output = temp.path().join("flpdf.pdf");
    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&primary)
        .args(["--pages"])
        .arg(&primary)
        .arg("1")
        .args(["--"])
        .arg(&flpdf_output)
        .output()
        .expect("flpdf should spawn");
    assert!(
        flpdf.status.success() || flpdf.status.code() == Some(3),
        "flpdf page operation failed: {}",
        String::from_utf8_lossy(&flpdf.stderr)
    );

    assert_eq!(
        widget_page_ref(&qpdf_output, "Malformed"),
        None,
        "qpdf omits an original widget's dangling /P after null resolution"
    );
    assert_eq!(
        widget_page_ref(&flpdf_output, "Malformed"),
        None,
        "flpdf must not infer copy provenance from widget indirectness"
    );
}

/// Two-page primary whose kept page 1 carries a *direct* (inline) Widget
/// annotation with `/P` pointing at page 2, which the selection drops. qpdf
/// does not run `fixCopiedAnnotations` for the first primary occurrence
/// (`QPDFJob.cc:2517-2585`), so the dropped page reference resolves to null
/// (via qpdf's page-driven null-out, independent of how it is referenced)
/// and the writer omits the key -- a live off-tree page-typed object that
/// was never dropped from the selection must never be classified the same
/// way (this scenario exercises the true dangling-`/P` shape directly,
/// bypassing a pre-existing, unrelated staleness in `rebuild_page_tree`'s
/// own widget materialization, which is outside the scope of this test.
fn acroform_original_direct_widget_with_dropped_sibling_page_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
          /Annots [<< /Type /Annot /Subtype /Widget /FT /Tx /T (DirectField) \
          /P 4 0 R /Rect [0 0 10 10] >>] >>\nendobj\n"
            .to_vec(),
        b"4 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\n".to_vec(),
        b"5 0 obj\n<< /Fields [] /DA (/Helvetica 12 Tf 0 g) >>\nendobj\n".to_vec(),
    ])
}

/// One page whose top-level field has a scalar `/Parent`. qpdf follows that
/// parent once through `getFullyQualifiedName` and `getTopLevelField`, issuing
/// its dictionary type warnings before filtering the non-dictionary result.
fn acroform_scalar_parent_field_pdf() -> Vec<u8> {
    assemble_pdf(&[
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [7 0 R] >>\nendobj\n".to_vec(),
        b"4 0 obj\n<< /Type /Unused >>\nendobj\n".to_vec(),
        b"5 0 obj\n<< /Fields [6 0 R] >>\nendobj\n".to_vec(),
        b"6 0 obj\n<< /FT /Tx /T (Top) /Parent 42 /Kids [7 0 R] >>\nendobj\n".to_vec(),
        b"7 0 obj\n<< /Type /Annot /Subtype /Widget /Parent 6 0 R /P 3 0 R /Rect [0 0 10 10] >>\nendobj\n".to_vec(),
    ])
}

/// A direct (inline) widget's dangling `/P` to a dropped sibling page is
/// stripped identically to an indirect widget's, matching qpdf.
#[test]
fn original_direct_widget_dropped_sibling_page_is_not_repaired() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = temp.path().join("primary.pdf");
    std::fs::write(
        &primary,
        acroform_original_direct_widget_with_dropped_sibling_page_pdf(),
    )
    .expect("write primary");

    let qpdf_output = temp.path().join("qpdf.pdf");
    Shell::new(QPDF)
        .arg(&primary)
        .args(["--pages", "."])
        .arg("1")
        .args(["--"])
        .arg(&qpdf_output)
        .assert()
        .success();

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&primary)
        .args(["--pages", "."])
        .arg("1")
        .args(["--"])
        .arg(&flpdf_output)
        .assert()
        .success();

    assert_eq!(
        widget_page_ref(&qpdf_output, "DirectField"),
        None,
        "qpdf omits a direct original widget's dangling /P after null resolution"
    );
    assert_eq!(
        widget_page_ref(&flpdf_output, "DirectField"),
        None,
        "flpdf must not repair a direct widget's /P to its current owner"
    );
}

#[test]
fn scalar_parent_field_warnings_match_qpdf_during_page_pruning() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = temp.path().join("primary.pdf");
    std::fs::write(&primary, acroform_scalar_parent_field_pdf()).expect("write primary");

    let qpdf_output = temp.path().join("qpdf.pdf");
    let qpdf = Shell::new(QPDF)
        .arg(&primary)
        .args(["--pages", ".", "1", "--"])
        .arg(&qpdf_output)
        .output()
        .expect("qpdf should spawn");
    assert_eq!(
        qpdf.status.code(),
        Some(3),
        "qpdf stderr: {:?}",
        qpdf.stderr
    );

    let flpdf_output = temp.path().join("flpdf.pdf");
    let flpdf = Command::cargo_bin("flpdf")
        .unwrap()
        .arg(&primary)
        .args(["--pages", ".", "1", "--"])
        .arg(&flpdf_output)
        .output()
        .expect("flpdf should spawn");
    assert_eq!(
        flpdf.status.code(),
        qpdf.status.code(),
        "flpdf stderr: {:?}",
        flpdf.stderr
    );

    let warning_lines = |stderr: &[u8]| {
        String::from_utf8_lossy(stderr)
            .lines()
            .filter(|line| line.starts_with("WARNING:"))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        warning_lines(&flpdf.stderr),
        warning_lines(&qpdf.stderr),
        "a scalar /Parent follows qpdf's warning-producing getKeyIfDict path; qpdf stderr: {}; flpdf stderr: {}",
        String::from_utf8_lossy(&qpdf.stderr),
        String::from_utf8_lossy(&flpdf.stderr),
    );
}

/// qpdf keeps the primary document's whole object-number space reserved while
/// it imports the next page source, so the first object a foreign `ObjCopier`
/// allocates lands at `primary_max + 1`. The QDF `%% Original object ID`
/// comments are the visible record of that allocator ordering, so compare the
/// full `--qdf` output rather than passing `--no-original-object-ids`, which is
/// what the qpdf `copy-annotations` suite does and which would hide an
/// allocator that starts one slot too high.
#[test]
fn foreign_source_allocator_identities_match_qpdf() {
    if !qpdf_available() {
        eprintln!("[SKIP cli_pages_acroform_qpdf] qpdf 11.9.0 is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary directory");
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let primary = manifest.join("../../tests/fixtures/compat/three-page.pdf");

    let foreign_fixtures = std::iter::once(FIXTURE)
        .chain(std::iter::once(NO_ACROFORM_FIXTURE))
        .chain(std::iter::once(
            "../../tests/fixtures/compat/form-fields-and-annotations.pdf",
        ))
        .chain(PROVENANCE_ORDER_FIXTURES);
    for foreign in foreign_fixtures {
        let foreign = manifest.join(foreign);

        let qpdf_output = temp.path().join("qpdf.pdf");
        let qpdf_status = Shell::new(QPDF)
            .args(["--static-id", "--qdf"])
            .arg(&primary)
            .arg("--pages")
            .arg(".")
            .arg(&foreign)
            .arg("--")
            .arg(&qpdf_output)
            .status()
            .expect("qpdf should spawn");
        assert!(
            qpdf_status.success(),
            "qpdf --pages should succeed for {}",
            foreign.display()
        );

        let flpdf_output = temp.path().join("flpdf.pdf");
        Command::cargo_bin("flpdf")
            .unwrap()
            .args(["--static-id", "--qdf"])
            .arg(&primary)
            .arg("--pages")
            .arg(".")
            .arg(&foreign)
            .arg("--")
            .arg(&flpdf_output)
            .assert()
            .success();

        let expected = std::fs::read(&qpdf_output).expect("read qpdf output");
        let actual = std::fs::read(&flpdf_output).expect("read flpdf output");
        assert_eq!(
            actual,
            expected,
            "merged output must match qpdf byte for byte for {}",
            foreign.display()
        );
    }
}

/// The primary's object-number ceiling is reserved so that foreign copies start
/// above it, but the number that ceiling comes from is attacker controlled: a
/// dangling reference in the body reaches the object cache, so a tiny malformed
/// file can name an arbitrarily high object. Reserving the range one slot at a
/// time would let that file drive an unbounded number of allocations, so this
/// pins that a 350-byte input with a dangling `100000000 0 R` still completes
/// and still agrees with qpdf. qpdf 12.4.3 parses that reference as a direct
/// null (`Objects::getObjectForParser`), so the expected bytes are the
/// committed 12.4.3 output (`tests/golden/qpdf12/README.md`).
#[test]
fn a_dangling_high_object_number_does_not_drive_allocation() {
    let temp = tempfile::tempdir().expect("temporary directory");
    let primary = temp.path().join("dangling.pdf");
    let mut bytes = b"%PDF-1.4\n".to_vec();
    let objects = [
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Dangling 100000000 0 R >>\nendobj\n".to_vec(),
        b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_vec(),
        b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>\nendobj\n".to_vec(),
    ];
    let mut offsets = Vec::with_capacity(objects.len());
    for object in &objects {
        offsets.push(bytes.len());
        bytes.extend_from_slice(object);
    }
    let xref_offset = bytes.len();
    bytes.extend_from_slice(b"xref\n0 4\n0000000000 65535 f \n");
    for offset in &offsets {
        bytes.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    bytes.extend_from_slice(
        format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes(),
    );
    std::fs::write(&primary, &bytes).expect("write fixture");

    let foreign = Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE);

    let flpdf_output = temp.path().join("flpdf.pdf");
    Command::cargo_bin("flpdf")
        .unwrap()
        .args(["--static-id", "--qdf"])
        .arg(&primary)
        .arg("--pages")
        .arg(".")
        .arg("1")
        .arg(&foreign)
        .arg("1")
        .arg("--")
        .arg(&flpdf_output)
        .assert()
        .success();

    assert_eq!(
        std::fs::read(&flpdf_output).expect("read flpdf output"),
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(
            "../../tests/golden/qpdf12/references/dangling-high-object-number/pages-qdf-static-id.pdf"
        ))
        .expect("read qpdf 12.4.3 output"),
        "merged output must match qpdf 12.4.3 byte for byte"
    );
}
