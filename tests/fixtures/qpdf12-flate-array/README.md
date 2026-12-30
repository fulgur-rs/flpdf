# One-element `/Filter` array parity fixtures

qpdf 12.4.3 treats a `/Filter` array with a single `/FlateDecode` (or `/Fl`)
like the bare name and keeps the stream's compressed bytes unless
`--recompress-flate` is given. `generate.py` writes `in.pdf`, whose content
streams use `[/FlateDecode]`, `[/Fl]`, an indirect element, an indirect
array, a two-filter array, an empty array and a bare name, then stores qpdf
12.4.3's results for each case in `cases.json`:

```sh
python3 generate.py /path/to/qpdf-12.4.3/bin/qpdf
```
