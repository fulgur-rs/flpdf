# Seeds copied from qpdf

`json/` and `qpdf_filters/<name>/` hold qpdf 11.9.0's fuzz seed corpora, copied
unchanged from qpdf's `fuzz/json_fuzzer_seed_corpus/` and
`fuzz/<name>_fuzzer_seed_corpus/` (commit
`3b97c9bd266b7c32ea36d3536e22dab77412886d`). File names are qpdf's SHA-1
names. `json/` seeds the `json` target; `crates/flpdf/tests/fuzz_regression_tests.rs`
replays both sets on stable, the way qpdf's `fuzz/qtest/fuzz.test` replays
them through each fuzzer.

QPDF is copyright (c) 2005-2024 Jay Berkenbilt and is licensed under the
Apache License, Version 2.0. You may obtain a copy of the License at
<http://www.apache.org/licenses/LICENSE-2.0>. A copy is also in this
repository's `LICENSE-APACHE`.
