# Copied-annotation, rotation and choice-list parity fixtures

`generate.py` writes the inputs and `cases.json`, then runs qpdf 12.4.3 on
each case in a scratch directory. `<case>.exit`, `<case>.stdout`,
`<case>.stderr` and `<case>.<output file>` are qpdf 12.4.3's results:

```sh
python3 generate.py /path/to/qpdf-12.4.3/bin/qpdf
```

- `acro-p.pdf`: a widget and a text annotation with `/P`, and a link
  annotation without `/P`.
- `annots-variants.pdf`: pages whose `/Annots` is a dictionary, an empty
  array and an array with a widget.
- `rotate.pdf` and `overlay.pdf`: `/Rotate` values outside 0 to 359.
- `choice.pdf`: a list box whose `/Opt` mixes strings and
  `[export display]` pairs.
- `no-acroform.pdf`: a widget in a file without `/AcroForm`.
- `orphan-widget.pdf`: a copy of `../compat/acroform-sig-orphan-widget.pdf`.
- `empty-indirect-annots.pdf`: a page whose `/Annots` is an indirect empty
  array, in a file without `/AcroForm`.
