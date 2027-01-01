# qpdf 12.4.3 test_driver fixtures

`no-space-compressed-object.pdf` is copied unchanged from qpdf 12.4.3's
`qpdf/qtest/qpdf/` directory (Apache License 2.0, see
`../qpdf-examples/QPDF-NOTICE.md`). qpdf's `test_driver 99` prints each item
of its catalog's `/QTest` array: two integer objects that sit next to each
other in an object stream with no white space between them.

`minimal.pdf`, `test102.pdf` and `compressed-metadata.pdf` are copied the same
way. `test_driver 102` reads `minimal.pdf` from the current directory through a
copied `QPDFJob` and writes `a.pdf`, which qpdf's suite compares with
`test102.pdf`. `test_driver 100` writes cleartext-metadata variants of
`compressed-metadata.pdf` and checks them itself.

`inspect.pdf` and `inspection-mode.out` are copied the same way.
`test_driver 101` turns on inspection mode, reads `inspect.pdf` from the
current directory and prints every object it found;
`inspection-mode.out` is that output with its warnings.

`issue-qm2v.pdf`, `name-tree.pdf`, `issue-qm2v-iterate.out` and
`name-tree-oscillate.out` are copied the same way from qpdf 12.4.4
(`qpdf/qtest/name-number-trees.test`). `test_driver 104` iterates a name tree
whose nodes are reachable more than once, and moves back and forth through a
valid one.
