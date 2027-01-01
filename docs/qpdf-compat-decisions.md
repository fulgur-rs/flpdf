# qpdf compat decisions registry

This document records, for each historical deviation point between flpdf and
qpdf's output, the current policy decision and the evidence behind it.

Each entry ID matches the beads issue that raised the question (mostly epic
`flpdf-9hc`).

## Policy (supersedes earlier "observable" decisions)

The pre-v1.0 policy in `CLAUDE.md` is **qpdf byte-identical**: any byte that
differs from qpdf 12.4.4 (11.9.0 before the 2027-01 pin move) is an flpdf bug. Earlier versions of this registry
accepted "observable" (structural / semantic) equivalence for several
writers. Those decisions predate the policy and are void; every entry below
has been re-evaluated against it. The only byte-changing exception is the
DEFLATE backend (`CLAUDE.md` deviation class (A)): the default miniz_oxide
build may differ, the `qpdf-zlib-compat` build must not.

## Conventions

Decision states:
- **byte-identical**: flpdf matches qpdf bytes. Evidence names the gate
  (qtest suite rows in `flpdf-qtest/parity/qtest-11.9.0.jsonl`, or a
  `qpdf-zlib-compat` byte test in this repository).
- **byte-identical (A)**: byte-identical under `qpdf-zlib-compat`; the default
  miniz_oxide build differs only in DEFLATE bytes, per deviation class (A).
- **not applicable**: qpdf has no such behaviour, and neither does flpdf.
- **divergent**: flpdf differs from qpdf. Every divergent entry names the
  tracking issue (Plane `FLPDF-n`) that will close it or the reason it
  cannot be closed.

`observable` and `deferred` are no longer valid states.

## Entries

Grouped by area for navigation.

### Pipeline callback adapters

#### `flpdf-6ftu` — `Pl_Function` is a qpdf C API boundary

**Decision:** divergent (scope-limited omission)
**Owner:** Mitsuru Hayasaka

**Evidence:** qpdf's `Pl_Function` class (`include/qpdf/Pl_Function.hh:37-62`,
`libqpdf/Pl_Function.cc:10-61`) has three constructors: one taking a
C++-native `std::function<void(unsigned char const*, size_t)>` callback
(not C-ABI-specific on its own), and two taking C-style function pointers
plus a `void*` udata for C callers. Only the C-style overloads are ever
actually called in qpdf 11.9.0's own source — `qpdf_write_json`
(`libqpdf/qpdf-c.cc:1936`) and custom logger destinations
(`libqpdf/qpdflogger-c.cc:58`), both C API wrapper files — and the
`std::function` overload has no caller anywhere in qpdf's codebase. The
qpdf core PDF reader/writer paths do not consume `Pl_Function` at all.

Because every actual `Pl_Function` construction in qpdf routes through the
C-style overload from a C API wrapper, there is no non-C-API qpdf
production consumer to port a Rust `PlFunction` stage for — flpdf lacking a
C ABI is why the two consumers that do exist are out of scope, not a claim
that the class itself is inherently C-specific. The Rust-native equivalent
to `qpdf_write_json`'s output callback is the caller-supplied `Pipeline`
passed to `Json::write` (`json/writer.rs:97`), which receives
already-serialized JSON bytes the same way the C callback does —
`Json::make_blob` is the opposite boundary, a producer closure that writes
raw bytes for `Json::write` to base64-encode into an inline string value,
not an output sink. Custom logger destinations correspond to `QPDFLogger`'s
`PipelineHandle`-typed setters (`logger.rs`'s `set_info`/`set_warn`/
`set_error`/`set_save`). These paths preserve callback bytes, error
propagation, and finish ownership for their actual Rust consumers. Do not
add a standalone `PlFunction` stage unless a future qpdf production
consumer actually calls its `std::function` overload, or a C ABI is
explicitly adopted.

### Stream encoding

#### `flpdf-9hc.5.4` — ObjStm stream wrapping with FlateDecode

**Decision:** byte-identical (A)  
**Evidence:** qtest `object-stream` (175 rows) and `xref-streams` (5 rows) all
pass; `tests/golden/compat-matrix.md` is `byte-equal: match` for every row
under `qpdf-zlib-compat`.

#### `flpdf-9hc.7.2` — LZWEncode encoder

**Decision:** not applicable  
**Evidence:** qpdf has no LZW encoder (only `Pl_LZWDecoder`); it never writes
`/LZWDecode` data it did not read. flpdf likewise ships only the decoder
(`crates/flpdf/src/pipeline/lzw.rs`).

#### `flpdf-9hc.10.4` — Add attachment from disk (compressed stream bytes-compat)

**Decision:** byte-identical (A)  
**Evidence:** qtest `attachments` (37 rows) all pass; the compat matrix's
`attachment-two-page.pdf` rows are `byte-equal: match`.

### CLI flag behaviour

#### `flpdf-9hc.12.2` — --normalize-content writer (whitespace/layout)

**Decision:** byte-identical  
**Evidence:** every qtest suite that uses `--normalize-content`
(`basic-parsing`, `content-preservation`, `extraction`) passes in full.

#### `flpdf-9hc.12.5` — --compress-streams=y/n (FlateDecode on/off)

**Decision:** byte-identical (A)  
**Evidence:** qtest `compression-level`, `decode-levels` and
`disable-filter-on-write` all pass.

#### `flpdf-9hc.13.3` — --deterministic-id (MD5 over output bytes)

**Decision:** byte-identical  
**Evidence:** qtest `deterministic-id` (19 rows) all pass, so the derived
`/ID` equals qpdf's. See also `flpdf-9hc.13.10` for the linearized case.

#### `flpdf-9hc.13.10` — linearized --deterministic-id /ID[1] (reproduce qpdf's first-pass digest)

**Decision:** byte parity achieved (reconstruct qpdf's first-pass digest buffer)
**Owner:** unassigned

**Context:** flpdf's linearized `rewrite --linearize --deterministic-id` output is **byte-identical to `qpdf 11.9.0 --linearize --deterministic-id`** on the stream-free fixture corpus (one/two/three-page), the changing identifier `/ID[1]` included. Reaching this required two things: aligning the classic linearized layout with qpdf (first-page object numbering — a page's `/Resources` subtree numbered ahead of its `/Contents`; physical placement — catalog emitted at the start of the first-page section, remaining body in ascending object number after `/E`; the Part-1 trailer `/ID` spacing; and recompressed-body `endstream` framing), **and** reproducing qpdf's deterministic-`/ID` seed exactly.

**How `/ID[1]` is reproduced:** qpdf computes the linearized deterministic ID during its **first write pass** and MD5-hashes that entire first-pass buffer through `%%EOF`, *before* the hint stream is written (`QPDFWriter::writeLinearized` → `computeDeterministicIDData`, qpdf 11.9.0). That pass-1 buffer differs from the final (pass-2) buffer only in length-preserving, reconstructible ways: the linearization parameter dict is emitted empty (`<< >>`, padded to the same region size so the first-page `xref` keyword still lands at its fixed offset), the primary hint stream object is **absent** (every object physically after it shifts down by the hint length), the first-page xref subsection carries formatted zero-offset entries (qpdf never back-patches it in pass 1), the first-page trailer `/Prev` is `0`, and every `/ID` array is all-zero. flpdf rebuilds that exact pass-1 buffer with one extra emission pass (`do_write_pass(.., pass1_digest = true)`; no convergence loop — pass 1 has no hint to converge), digests it (`md5` → `det_id_data`), forms the seed `det_id_data + " QPDF " + Σ(" " + Info_string_value)`, and `md5`s the seed to get `/ID[1]` (`/ID[0]` = source `/ID[0]` when present, else `/ID[1]`). The reconstructed pass-1 buffer is verified byte-for-byte against `qpdf --linearize-pass1` (md5 one-page `cdb6b8f1…`, two-page `15d4c05c…`, three-page `52c00da9…`).

**Scope:** the strict `/ID` byte parity applies to the **classic stream-free path** (`objstm_layout.is_empty()`), which is the corpus. When ObjStm / xref-stream output is requested, qpdf's first pass uses xref *streams* (a different pass-1 layout), so flpdf keeps the prior behaviour there: a self-stable deterministic `/ID` digested from its own final buffer. Byte parity for the ObjStm pass-1 layout is out of scope.

**Consequence for tests:** the strict byte-identity tests (`{one,two,three}_page_linearized_is_byte_identical_to_qpdf` in `crates/flpdf/tests/cmp_linearize_tests.rs`, gated on `qpdf-zlib-compat`) now PASS (un-`#[ignore]`d). The `*_structurally_byte_identical_to_qpdf` tests are retained as a narrower diagnostic (they mask the `/ID[1]` hex run before comparing, isolating a layout regression from an `/ID[1]`-digest regression). `tests/golden/compat-matrix.md` is unaffected: its `byte-equal` column reflects the default Pure-Rust build (miniz_oxide deflate, `/ID` elided from the fingerprint) and intentionally stays `diverge`; the `/ID` byte parity here is the feature-gated `qpdf-zlib-compat` + `--deterministic-id` combination, verified by `cmp_linearize_tests` rather than the matrix.

### Appearance generation

#### `flpdf-9hc.9.5` / `.9.6` / `.9.7` — Tx, Btn and Ch appearance stream renderers

**Decision:** byte-identical  
**Evidence:** qtest `appearance-streams` (27 rows) and the
`--generate-appearances` rows of `copy-annotations` pass. The approximations
an earlier revision listed here (auto-size `(bbox_h - 2.0).clamp(4.0, 12.0)`,
ZapfDingbats `0.7 x em` centering, unrendered `/MK/BG` and `/MK/BC`) no longer
exist in the code.

### Annotation / form rendering

#### `flpdf-9hc.9.8` — Annotation flattening (Form XObject + Do op into page content)

**Decision:** byte-identical  
**Evidence:** qtest `flatten-annotations` (20 rows) all pass.

#### `flpdf-9hc.9.9` — /Rotate flattening (CTM + box transform)

**Decision:** byte-identical  
**Evidence:** the `--flatten-rotation` rows of `page-api` and `rotate-pages`
pass in full.

#### `flpdf-9hc.16.3` — Destination content stream patching (q cm Do Q)

**Decision:** byte-identical  
**Evidence:** every qtest suite that uses `--overlay`/`--underlay`
(`arg-parsing`, `copy-annotations`, `form-xobject`) passes in full.

### JSON output

#### `flpdf-9hc.11.1` — JSON formatting policy (key order, indentation)

**Decision:** byte-identical  
**Evidence:** qtest `json` (69 rows) and `qpdf-json` (139 passing rows; the
other 6 are represented by Rust tests) compare flpdf's JSON output with qpdf's
fixtures byte for byte. The earlier "structural equivalence" decision is void.

### Identifier generation

#### `flpdf-9hc.4.4` — File key generation (random vs deterministic)

**Decision:** divergent (unobservable), tracked as FLPDF-23  
**Rationale:** For V=5 R=6 both qpdf and flpdf draw the file key from a CSPRNG,
so no two runs of either tool agree and the bytes are not comparable. The
remaining gap is structural: qpdf draws through `QUtil::initializeWithRandomBytes`
and an injectable `RandomDataProvider`, flpdf calls `getrandom` directly
(`writer.rs`). FLPDF-23 ports the provider seam so a fixed provider reproduces
qpdf's bytes.

#### `flpdf-9hc.13.2` — default /ID generation (random per save)

**Decision:** divergent (unobservable), tracked as FLPDF-23  
**Rationale:** Without `--static-id` or `--deterministic-id`, qpdf's
`generateID` (`QPDFWriter.cc:1823-1909`) MD5-hashes the current time in
seconds, the output file name and the `/Info` string values, so its `/ID`
changes from run to run. flpdf seeds the changing `/ID` from plain random
bytes (`writer.rs` `generate_id_handle`). Neither output is reproducible, but
the algorithms differ; FLPDF-23 ports qpdf's seed construction.
`tests/golden/compat-matrix.md` elides the `/ID` array for this reason. The
static and deterministic modes are byte-identical (`.13.3`, `.13.10`).

### Object renumbering

#### `flpdf-9hc.32` — Plain-rewrite object renumbering (Catalog-first)

**Decision:** byte-identical (A)  
**Evidence:** every row of `tests/golden/compat-matrix.md` is
`byte-equal: match` under `qpdf-zlib-compat`, which includes the renumbered
object order, stream-dictionary key order (the former `flpdf-tqu1`) and
DEFLATE bytes (the former `flpdf-onao`). `crates/flpdf/tests/cmp_diff_zero_tests.rs`
holds the per-fixture assertions.

### Program name

#### FLPDF-5 — program name from `FLPDF_PROGNAME`

**Decision:** divergent, tracked as FLPDF-5  
**Rationale:** qpdf derives `whoami` from `argv[0]`. flpdf's qpdf-compatible
route (`run_qpdf_job` in `crates/flpdf-cli/src/main.rs`) also uses `argv[0]`
but lets the `FLPDF_PROGNAME` environment variable override it so the qtest
shim can present flpdf as `qpdf`; the native subcommand surface (`progname()`)
defaults to `flpdf`. This changes only diagnostic prefixes, and only when the
variable is set.

## Cross-references

- `docs/qpdf-correspondence.md`: per-file qpdf correspondence, including
  approved and pending (⚪) structural deviations.
- `tests/golden/compat-matrix.md`: the writer byte-parity baseline.
- `flpdf-qtest/parity/qtest-11.9.0.jsonl`: per-row qtest state; the evidence
  above cites its suite counts as of 2026-12-19.

## Stale-entry check (manual)

To verify the registry covers every current `needs-review` subtask:

```shell
bd list --label=needs-review
```

Compare the IDs with this document's `#### \`<id>\`` headers. New
`needs-review` subtasks must be added here within the PR that introduces
them.
