# Damaged inputs for qpdf 12.4.3 recovery parity

`generate.py` writes each case as `<name>.pdf`. Each `<name>.out` is
`qpdf --check <name>.pdf` from qpdf 12.4.3, run in this directory: the exit
code on the first line, then stdout, then stderr.

The cases cover qpdf 12.4.3's cross-reference stream checks
(`processXRefW`, `processXRefSize`, `processXRefIndex`, `insertXrefEntry`),
its object stream header checks (`resolveObjectsInStream`), its
`reconstruct_xref` recovery (including the late-`startxref` step) and its `getAllPages` repairs on a
reconstructed file. `crates/flpdf-cli/tests/cli_qpdf12_recovery.rs` runs
`flpdf --check` on each file and compares the result.

To regenerate:

    python3 generate.py . /path/to/qpdf-12.4.3/bin/qpdf
