# tests/golden/qpdf12 — qpdf 12.4.3 reference outputs

Outputs produced by qpdf 12.4.3 for cases where its output differs from
qpdf 11.9.0 (the CI oracle), so tests compare flpdf against these committed
bytes instead of running the 11.9.0 binary.

| File | Command |
| --- | --- |
| `one-page-linearize-compress-n.pdf`, `one-page-linearize-compress-n-pass1.pdf` | `qpdf --linearize --static-id --compress-streams=n --linearize-pass1=one-page-linearize-compress-n-pass1.pdf tests/fixtures/compat/one-page.pdf one-page-linearize-compress-n.pdf` |
| `raw-xref/<case>.stdout.txt`, `raw-xref/<case>.stderr.txt` | qpdf run in the directory holding the fixtures that `crates/flpdf-cli/tests/cli_raw_xref_identity.rs` writes (`in-use.pdf`, `matching.pdf`, `prev.pdf`): `show-xref-in-use` = `qpdf --show-xref in-use.pdf`, `check-in-use` = `qpdf --check in-use.pdf`, `check-matching` = `qpdf --check matching.pdf`, `show-xref-prev` = `qpdf --show-xref prev.pdf`, `json-matching` = `qpdf --json=2 matching.pdf`, `json-object-<sel>` = `qpdf --json=2 --json-object=<sel> matching.pdf`, `show-object-5-65536` = `qpdf --show-object=5,65536 matching.pdf` |
| `object-zero-in-use.json.txt` | `qpdf --json=2 --json-output=2 obj0.pdf`, where `obj0.pdf` is `tests/fixtures/compat/one-page.pdf` with its first `0000000000 65535 f ` xref row replaced by `0000000009 00000 n ` |
| `direct-outlines-linearize-objstm.pdf` | `qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 tests/fixtures/json-diff/direct-outlines.pdf direct-outlines-linearize-objstm.pdf` |
| `linearize-first-page-shared-by-trailer.pdf`, `linearize-other-page-shared-by-trailer.pdf` | `qpdf --deterministic-id --linearize <input> <output>` on the inputs that `crates/flpdf-cli/tests/cli_linearize_stop_on_error.rs` builds (a page also named by a non-Root trailer key) |
| `outlines-80-200-linearize-objstm-compress-n.pdf`, `outlines-80-200-linearize-objstm-compress-n-pass1.pdf` | `qpdf --linearize --static-id --compress-streams=n --object-streams=generate --linearize-pass1=outlines-80-200-linearize-objstm-compress-n-pass1.pdf tests/fixtures/compat/objstm-lin-outlines-80-200.pdf outlines-80-200-linearize-objstm-compress-n.pdf` |
| `annotated-multi-source-linearize.pdf` | `qpdf --static-id --linearize $F/form-fields-and-annotations.pdf --pages $F/form-fields-and-annotations.pdf 1 $F/fxo-red-with-existing-acroform.pdf 1 -- annotated-multi-source-linearize.pdf` (`F=tests/fixtures/compat`) |

## `references/<stem>/<file>`

Overrides for `tests/golden/references/<stem>/<file>`: tests read them through
`crates/flpdf/tests/common` `golden_reference_path`, which prefers this copy.
They differ from qpdf 11.9.0 because qpdf 12.4.3 writes a stream whose
`/Length` is 0 without compression (`QPDFWriter.cc:1581-1585`) and parses a
reference to an object missing from the xref table, read after the file is
opened, as a direct null (`Objects::getObjectForParser`), and because qpdf
12.4.2+ assigns linearization parts from one category per written object
(`Lin::prepare`, `QPDF_linearization.cc`), which changes many linearized
layouts.

| Files | Command (qpdf 12.4.3; `F=tests/fixtures/compat`) |
| --- | --- |
| `null-visible-*/{disable,preserve,generate,stream-compress,deterministic-id}.pdf` | `tests/golden/regenerate.sh` run with a `qpdf` on `PATH` that is qpdf 12.4.3, copying only the outputs that changed |
| `null-visible-matrix-objstm/disable.pdf` | `qpdf --object-streams=disable --static-id $F/null-visible-matrix-objstm.pdf` |
| `<stem>/linearize.pdf`, `<stem>/linearize-objstm.pdf` | `qpdf --linearize --deterministic-id [--object-streams=generate] $F/<stem>.pdf` |
| `<stem>/linearize-objstm-preserve.pdf` | `qpdf --linearize --deterministic-id --object-streams=preserve $F/<stem>.pdf` |
| `null-visible-stale-generation/linearize-{disable,preserve}.pdf` | `qpdf --linearize --deterministic-id --object-streams={disable,preserve} $F/null-visible-stale-generation.pdf` |
| `<stem>/preserve-unreferenced-deterministic-id.pdf` | `qpdf --deterministic-id --object-streams=preserve --preserve-unreferenced $F/<stem>.pdf` |
| `<stem>/qdf-preserve-unreferenced.pdf` | `qpdf --static-id --qdf --preserve-unreferenced $F/<stem>.pdf` |
| `compressible-stale-generation-alias/generate{,-reversed,-dangling-higher-generation}.pdf` | `qpdf --static-id --object-streams=generate` on `$F/compressible-stale-generation-alias.pdf`, on that file with `[3 0 R 3 1 R]` swapped to `[3 1 R 3 0 R]`, and on that file with `3 1 obj` and its xref row renumbered to generation 0 (as `compressible_object_owner_tests.rs` builds them) |
| `dangling-high-object-number/pages-qdf-static-id.pdf` | `qpdf --static-id --qdf dangling.pdf --pages . 1 $F/acroform-sig-widget.pdf 1 --`, where `dangling.pdf` is the file `a_dangling_high_object_number_does_not_drive_allocation` writes |
| `null-visible-preserve-unreachable/pages-two-page-preserve-unreferenced-static-id.pdf` | `qpdf --static-id --preserve-unreferenced $F/null-visible-preserve-unreachable.pdf --pages $F/two-page.pdf 1-z . 1 --` |
