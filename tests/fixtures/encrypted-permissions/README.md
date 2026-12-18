# Revision-aware permission fixtures

Generated with qpdf 11.9.0 from `../minimal.pdf` (user password `user`,
owner password `owner`):

```sh
qpdf --static-id --allow-weak-crypto --encrypt user owner 40 \
    --extract=n --modify=n -- ../minimal.pdf r2-no-extract-no-modify.pdf
qpdf --static-id --allow-weak-crypto --encrypt user owner 128 --use-aes=n \
    --accessibility=n --assemble=n --print=low --annotate=n \
    -- ../minimal.pdf r3-restricted.pdf
```

The expected `Pdf::allow_*` answers in
`crates/flpdf/tests/permission_allow_tests.rs` are the nine permission lines
`qpdf --show-encryption --password=user <file>` prints for each fixture.
