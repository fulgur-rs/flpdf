# Fixtures copied from qpdf 12.4.3's test suite

Each file here is copied unchanged from qpdf 12.4.3's `qpdf/qtest/qpdf/`
(commit `ef1d5e746fff340928cbc8ee4dffe82074abbbc7`).
`crates/flpdf/tests/qpdf_12_4_3_crash_regression_tests.rs` replays them: they
are the inputs on which flpdf crashed in qpdf 12.4.3's `bound-checks` and
`qpdf-json` suites (and bound-checks 4, the overflow case beside them), and the `.out` files are qpdf's expected `--check` output.

qpdf is copyright (c) 2005-2021 Jay Berkenbilt, 2022-2026 Jay Berkenbilt and
Manfred Holger, and is licensed under the
Apache License, Version 2.0. You may obtain a copy of the License at
<http://www.apache.org/licenses/LICENSE-2.0>. A copy is also in this
repository's `LICENSE-APACHE`.
