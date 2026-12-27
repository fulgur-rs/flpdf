# SOURCE_DATE_EPOCH parity fixtures

`in.pdf` is a copy of `tests/fixtures/compat/one-page.pdf`. The `expected-*`
files are qpdf 12.4.3 output, written in this directory with
`SOURCE_DATE_EPOCH=1612969439`:

```sh
qpdf --stream-data=preserve in.pdf out.pdf                  # expected-sde.pdf
qpdf --stream-data=preserve --linearize in.pdf out.pdf      # expected-sde-linearized.pdf
qpdf --stream-data=preserve in.pdf --add-attachment in.pdf -- out.pdf
qpdf --list-attachments --verbose out.pdf                   # expected-attachments.txt
```

The output file name is part of qpdf's /ID seed, so every command writes
`out.pdf`.
