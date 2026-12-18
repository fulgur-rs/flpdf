# qpdf fuzz crash reproducers

The `*.fuzz` files in this directory are copied unchanged from qpdf 11.9.0,
`fuzz/qpdf_extra/` (commit `3b97c9bd266b7c32ea36d3536e22dab77412886d`). They
are OSS-Fuzz reproducers for crashes and hangs that qpdf has fixed; qpdf replays
them through `qpdf_fuzzer` in `fuzz/qtest/fuzz.test` (`fuzz/CMakeLists.txt`).
flpdf replays them through the `roundtrip` and `xref` pipelines in
`crates/flpdf/tests/fuzz_regression_tests.rs`.

QPDF is copyright (c) 2005-2024 Jay Berkenbilt and is licensed under the
Apache License, Version 2.0. You may obtain a copy of the License at
<http://www.apache.org/licenses/LICENSE-2.0>. A copy is also in this
repository's `LICENSE-APACHE`.
