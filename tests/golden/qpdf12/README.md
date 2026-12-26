# tests/golden/qpdf12 — qpdf 12.4.3 reference outputs

Outputs produced by qpdf 12.4.3 for cases where its output differs from
qpdf 11.9.0 (the CI oracle), so tests compare flpdf against these committed
bytes instead of running the 11.9.0 binary.

| File | Command |
| --- | --- |
| `one-page-linearize-compress-n.pdf`, `one-page-linearize-compress-n-pass1.pdf` | `qpdf --linearize --static-id --compress-streams=n --linearize-pass1=one-page-linearize-compress-n-pass1.pdf tests/fixtures/compat/one-page.pdf one-page-linearize-compress-n.pdf` |
| `raw-xref/<case>.stdout.txt`, `raw-xref/<case>.stderr.txt` | qpdf run in the directory holding the fixtures that `crates/flpdf-cli/tests/cli_raw_xref_identity.rs` writes (`in-use.pdf`, `matching.pdf`, `prev.pdf`): `show-xref-in-use` = `qpdf --show-xref in-use.pdf`, `check-in-use` = `qpdf --check in-use.pdf`, `check-matching` = `qpdf --check matching.pdf`, `show-xref-prev` = `qpdf --show-xref prev.pdf`, `json-matching` = `qpdf --json=2 matching.pdf`, `json-object-<sel>` = `qpdf --json=2 --json-object=<sel> matching.pdf`, `show-object-5-65536` = `qpdf --show-object=5,65536 matching.pdf` |
| `object-zero-in-use.json.txt` | `qpdf --json=2 --json-output=2 obj0.pdf`, where `obj0.pdf` is `tests/fixtures/compat/one-page.pdf` with its first `0000000000 65535 f ` xref row replaced by `0000000009 00000 n ` |
