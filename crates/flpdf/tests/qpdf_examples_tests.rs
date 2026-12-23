//! Ports of qpdf's example programs (`examples/*.cc`), checked against the
//! expected outputs of qpdf's `examples/qtest` suites.
//!
//! Each module under `qpdf_examples/` ports one program onto the flpdf API,
//! step for step, and holds the tests that replay its `.test` file. Fixtures
//! are under `tests/fixtures/qpdf-examples/` (see its `QPDF-NOTICE.md`).

mod qpdf_examples;
