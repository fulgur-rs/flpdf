# pdf-mod-info linearized outputs

`linearized-N.pdf` is what qpdf 11.9.0's `examples/pdf-mod-info` writes for
case N of `examples/qtest/mod-info.test` (with `--static-id`), before the
test's `qpdf -qdf` step turns it into `files/N.qdf`. They hold Flate streams,
so `crates/flpdf/tests/qpdf_examples/mod_info.rs` compares them only with the
`qpdf-zlib-compat` feature.
