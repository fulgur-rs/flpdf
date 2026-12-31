# JPEG quality and image dimension parity fixtures

`generate.py` writes the inputs, the job JSON files and `cases.json`, makes
`rgb-dct.pdf` with qpdf itself, then runs qpdf 12.4.3 on each case in a
scratch directory. `<case>.exit`, `<case>.stdout`, `<case>.stderr` and
`<case>.<output file>` are qpdf 12.4.3's results:

```sh
python3 generate.py /path/to/qpdf-12.4.3/bin/qpdf
```

- `rgb.pdf`, `gray.pdf`, `cmyk.pdf`: one 160x160 Flate-encoded image in each
  color space qpdf can optimize.
- `rgb-dct.pdf`: `rgb.pdf` after qpdf's default `--optimize-images`.
- `real-width.pdf`, `negative-width.pdf`, `real-height.pdf`: images whose
  `/Width` or `/Height` is a real outside the unsigned range, a negative
  integer and a fractional real.
