# Fixtures copied from qpdf's examples

Each directory and `.test` file here is copied unchanged from qpdf 11.9.0's
`examples/qtest/` (commit `3b97c9bd266b7c32ea36d3536e22dab77412886d`).
`crates/flpdf/tests/qpdf_examples_tests.rs` ports the matching programs from
qpdf's `examples/*.cc` onto the flpdf API and checks them against these
expected outputs, the way each `.test` file checks the C++ program.

QPDF is copyright (c) 2005-2024 Jay Berkenbilt and is licensed under the
Apache License, Version 2.0. You may obtain a copy of the License at
<http://www.apache.org/licenses/LICENSE-2.0>. A copy is also in this
repository's `LICENSE-APACHE`.
