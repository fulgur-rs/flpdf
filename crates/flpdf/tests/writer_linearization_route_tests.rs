//! Route contracts for the writer and linearization ObjectHandle paths.
//!
//! These are structural claims about which route the code takes, and they are
//! checked by reading the production source. Claims about what the route
//! *costs* — ownership, residency, allocation counts — do not belong here,
//! because a source match cannot see a reintroduced copy that is spelled
//! differently: `linearization_allocation_tests.rs` measures those instead.

fn production_source(source: &str, test_module: &str) -> String {
    let source = source.replace("\r\n", "\n");
    source
        .split_once(test_module)
        .map_or(source.clone(), |(production, _)| production.to_owned())
}

#[test]
fn full_rewrite_root_reconciliation_has_no_legacy_snapshot_bridge() {
    let source = include_str!("../src/writer.rs").replace("\r\n", "\n");
    let route = source
        .split_once("pub(crate) fn emit_canonical_pdf")
        .and_then(|(_, rest)| rest.split_once("fn emit_canonical_pdf_inner"))
        .map(|(route, _)| route)
        .expect("full-rewrite writer route exists");

    assert!(route.contains("emit_canonical_pdf_inner"));
    assert!(!route.contains("snapshot_catalog_extensions"));
    assert!(!route.contains("restore_catalog_extensions"));
    assert!(
        !route.contains(".materialize()"),
        "Root reconciliation must not rebuild a legacy Object snapshot"
    );
    assert!(
        !route.contains("Object::Dictionary"),
        "Root reconciliation must remain on the canonical handle graph"
    );
    for legacy_bridge in [
        "snapshot_catalog_extensions",
        "restore_catalog_extensions",
        "inject_adbe_extension",
        "strip_adbe_extension",
    ] {
        assert!(
            !source.contains(legacy_bridge),
            "legacy ADBE bridge {legacy_bridge} must be removed after root cutover"
        );
    }
}

#[test]
fn linearization_id_construction_is_handle_native() {
    let source = production_source(
        include_str!("../src/linearization/writer.rs"),
        "\n#[cfg(test)]\nmod tests {",
    );

    let finalize = source
        .split_once("fn finalize_linearized_id")
        .and_then(|(_, rest)| rest.split_once("/// Build qpdf's pass-1 `/ID`"))
        .map(|(function, _)| function)
        .expect("linearization final ID helper exists");
    assert!(finalize.contains("-> Result<ObjectHandle>"));
    assert!(!finalize.contains("Object::"));

    let pass1 = source
        .split_once("fn linearization_pass1_id")
        .and_then(|(_, rest)| rest.split_once("/// Reserve the **first-page (Part-1)"))
        .map(|(function, _)| function)
        .expect("linearization pass-1 ID helper exists");
    assert!(pass1.contains("-> ObjectHandle"));
    assert!(!pass1.contains("Object::"));

    assert!(!source.contains("fn id_object_to_handle"));
    let implementation = source
        .split_once("fn write_linearized_impl")
        .map(|(_, rest)| rest)
        .expect("linearization implementation exists");
    assert!(!implementation.contains("id_object_to_handle"));
    assert!(
        implementation.contains("FinalLinearizedLayout"),
        "final linearization coordinates must be derived from pass-1 metadata"
    );
    assert!(
        implementation.contains("final_source_trailer"),
        "final IDs must be emitted through the final trailer view"
    );
    assert!(
        !implementation.contains("patch_linearized_deterministic_id"),
        "canonical final pass must not scan and patch an output buffer"
    );
}

#[test]
fn linearization_final_route_uses_the_measured_xref_ownership_handoff() {
    let source = production_source(
        include_str!("../src/linearization/writer.rs"),
        "\n#[cfg(test)]\nmod tests {",
    );
    let implementation = source
        .split_once("fn write_linearized_impl")
        .map(|(_, rest)| rest)
        .expect("linearization implementation exists");
    assert!(
        implementation.contains("xref_offsets: pass1_output.xref_offsets"),
        "the final metadata owner must take the writer-owned pass-1 xref map"
    );
    assert!(
        implementation.contains("Some(offsets.into_document(final_bytes))"),
        "the in-memory result must use the measured ownership-transfer helper"
    );
    let pass = source
        .split_once("fn do_write_pass")
        .and_then(|(_, rest)| rest.split_once("// ---------------------------------------------------------------------------\n// Public API"))
        .map(|(function, _)| function)
        .expect("linearized pass writer exists");
    assert!(
        pass.contains("layout.xref_offsets") && pass.contains("layout.lengths"),
        "the final pass must borrow both writer-owned layout maps"
    );
}

#[test]
fn linearized_objstm_page_filter_uses_raw_generation_identity() {
    let source = production_source(
        include_str!("../src/linearization/writer.rs"),
        "\n#[cfg(test)]\nmod tests {",
    );
    let resolve_batches = source
        .split_once("fn resolve_batches")
        .and_then(|(_, rest)| {
            rest.split_once("/// Build the layout from an already-resolved batch plan")
        })
        .map(|(function, _)| function)
        .expect("linearized ObjStm batch resolver exists");
    let resolve_batches = resolve_batches
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");

    assert!(resolve_batches.contains("PageDocumentHelper::new(pdf) .get_all_pages()?"));
    assert!(resolve_batches.contains("filter_page_dictionary_batches("));
    assert!(
        !resolve_batches.contains("pages::page_refs(pdf)"),
        "linearized ObjStm page filtering must not project raw qpdf page identities"
    );
}

#[test]
fn prepare_file_for_write_is_owned_by_the_common_writer_boundary() {
    let writer_source = include_str!("../src/writer.rs").replace("\r\n", "\n");
    let write = writer_source
        .split_once("pub fn write(&mut self) -> Result<()>")
        .and_then(|(_, rest)| rest.split_once("    /// Return the output identity"))
        .map(|(function, _)| function)
        .expect("PdfWriter::write exists");
    assert_eq!(
        write.matches("prepare_file_for_write").count(),
        1,
        "the common PdfWriter route must prepare the graph exactly once"
    );

    let linearization_source = include_str!("../src/linearization/writer.rs").replace("\r\n", "\n");
    let linearization_route = linearization_source
        .split_once("pub(crate) fn write_linearized_for_pdf_writer")
        .and_then(|(_, rest)| rest.split_once("/// Append qpdf's pass-1 debugging comments"))
        .map(|(function, _)| function)
        .expect("PdfWriter linearization route exists");
    assert!(
        !linearization_route.contains("prepare_linearization_catalog"),
        "linearization must consume the common preparation boundary"
    );
}
