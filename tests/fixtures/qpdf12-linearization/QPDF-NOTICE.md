# Inputs copied from qpdf 12.4.3's test suite

The `.pdf` files here are copied unchanged from qpdf 12.4.3's
`qpdf/qtest/qpdf/` (commit `ef1d5e746fff340928cbc8ee4dffe82074abbbc7`).
`generate.py` records qpdf 12.4.3's `--show-linearization` and
`--check-linearization` results for them, and
`crates/flpdf-cli/tests/cli_qpdf12_linearization.rs` compares flpdf with those
results.

qpdf is copyright (c) 2005-2021 Jay Berkenbilt, 2022-2026 Jay Berkenbilt and
Manfred Holger, and is licensed under the
Apache License, Version 2.0. You may obtain a copy of the License at
<http://www.apache.org/licenses/LICENSE-2.0>. A copy is also in this
repository's `LICENSE-APACHE`.
