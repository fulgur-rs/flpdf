# `--remove-*` parity fixtures

`generate.py` writes the three inputs and runs qpdf 12.4.3 on each case. The
`*.out.pdf` files are qpdf 12.4.3 output (`--qdf --static-id`, or the job
JSON in `remove-all.json`):

```sh
python3 generate.py /path/to/qpdf-12.4.3/bin/qpdf
```

- `in.pdf` has a Catalog with `/Metadata`, `/StructTreeRoot`, `/MarkInfo`
  and `/AcroForm`, and an `/Info` with `/Title` and a direct `/ModDate`.
- `in-no-moddate.pdf` has an `/Info` with no `/ModDate`.
- `in-indirect-moddate.pdf` has a `/ModDate` stored as an indirect string.
- `in-info-not-dict.pdf` has a trailer `/Info` that points to an integer.
