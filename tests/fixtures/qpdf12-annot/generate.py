#!/usr/bin/env python3
"""Write the annotation/rotation/choice parity inputs and qpdf 12.4.3's outputs.

Usage: python3 generate.py <qpdf 12.4.3 binary>

Each case in cases.json is run in a scratch directory that holds copies of
the inputs. Its exit status, stdout and stderr and every output file are
stored next to this script as `<case>.<file>`.
"""
import json
import pathlib
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
CONTENT = b"BT /F1 12 Tf 72 720 Td (Hi) Tj ET"


def pdf(objects):
    """Build a classic-xref PDF. Object 1 is the Catalog. A body given as
    (dict, data) is written as a stream."""
    out = bytearray(b"%PDF-1.7\n")
    offsets = []
    for number, body in enumerate(objects, start=1):
        offsets.append(len(out))
        if isinstance(body, tuple):
            head, data = body
            out += b"%d 0 obj\n<< %s /Length %d >>\nstream\n" % (number, head, len(data))
            out += data + b"\nendstream\nendobj\n"
        else:
            out += b"%d 0 obj\n" % number + body + b"\nendobj\n"
    xref = len(out)
    size = len(objects) + 1
    out += b"xref\n0 %d\n0000000000 65535 f \n" % size
    out += b"".join(b"%010d 00000 n \n" % offset for offset in offsets)
    out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (size, xref)
    return bytes(out)


PAGE = b"/Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >>"

# One page with a widget that has /P, a text annotation with /P and a link
# annotation without /P.
ACRO_P = pdf([
    b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] /DA (/Helv 0 Tf 0 g) >> >>",
    b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    b"<< " + PAGE + b" /Contents 4 0 R /Annots [5 0 R 6 0 R 7 0 R] >>",
    (b"", CONTENT),
    b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /V (x) /P 3 0 R"
    + b" /Rect [100 100 200 120] >>",
    b"<< /Type /Annot /Subtype /Text /P 3 0 R /Rect [10 10 30 30] /Contents (note) >>",
    b"<< /Type /Annot /Subtype /Link /Rect [40 40 60 60] >>",
])

# Page 1 has a dictionary /Annots, page 2 an empty array and page 3 a widget.
ANNOTS_VARIANTS = pdf([
    b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [8 0 R] >> >>",
    b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>",
    b"<< " + PAGE + b" /Contents 6 0 R /Annots << /Bad true >> >>",
    b"<< " + PAGE + b" /Contents 6 0 R /Annots [] >>",
    b"<< " + PAGE + b" /Contents 6 0 R /Annots [8 0 R] >>",
    (b"", CONTENT),
    b"null",
    b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (other) /V (y) /P 5 0 R"
    + b" /Rect [100 300 200 320] >>",
])

# Pages whose /Rotate values are outside 0..359.
ROTATE = pdf([
    b"<< /Type /Catalog /Pages 2 0 R >>",
    b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>",
    b"<< " + PAGE + b" /Contents 6 0 R /Rotate -270 >>",
    b"<< " + PAGE + b" /Contents 6 0 R /Rotate 450 >>",
    b"<< " + PAGE + b" /Contents 6 0 R /Rotate -540 >>",
    (b"", CONTENT),
])

# An overlay page with /Rotate 990 that carries a form field.
OVERLAY = pdf([
    b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] >> >>",
    b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    b"<< " + PAGE + b" /Contents 4 0 R /Rotate 990 /Annots [5 0 R] >>",
    (b"", CONTENT),
    b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (over) /V (z) /P 3 0 R"
    + b" /Rect [100 500 300 520] >>",
])

# A list box whose /Opt mixes plain strings and [export display] pairs.
CHOICE = pdf([
    b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R]"
    + b" /DR << /Font << /F1 6 0 R >> >> /DA (/F1 10 Tf 0 g) >> >>",
    b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    b"<< " + PAGE + b" /Contents 4 0 R /Annots [5 0 R] >>",
    (b"", CONTENT),
    b"<< /Type /Annot /Subtype /Widget /FT /Ch /T (list) /DA (/F1 10 Tf 0 g)"
    + b" /Opt [(one) [(2) (two)] [(3)] [(4) 7] (five)] /V (two)"
    + b" /Rect [100 100 200 180] /P 3 0 R >>",
    b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
])

# A widget on a page of a file without /AcroForm.
NO_ACROFORM = pdf([
    b"<< /Type /Catalog /Pages 2 0 R >>",
    b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    b"<< " + PAGE + b" /Contents 4 0 R /Annots [5 0 R] >>",
    (b"", CONTENT),
    b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /Rect [1 1 2 2] /P 3 0 R >>",
])

# A page whose /Annots is an indirect empty array, in a file without /AcroForm.
EMPTY_INDIRECT_ANNOTS = pdf([
    b"<< /Type /Catalog /Pages 2 0 R >>",
    b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots 5 0 R >>",
    b"null",
    b"[]",
])

INPUTS = {
    "empty-indirect-annots.pdf": EMPTY_INDIRECT_ANNOTS,
    "orphan-widget.pdf": (HERE / "../compat/acroform-sig-orphan-widget.pdf").read_bytes(),
    "acro-p.pdf": ACRO_P,
    "annots-variants.pdf": ANNOTS_VARIANTS,
    "rotate.pdf": ROTATE,
    "overlay.pdf": OVERLAY,
    "choice.pdf": CHOICE,
    "no-acroform.pdf": NO_ACROFORM,
}

QDF = ["--qdf", "--static-id", "--no-original-object-ids"]
CASES = {
    "pages-dup": {"args": QDF + ["acro-p.pdf", "--pages", ".", "1,1", "--", "out.pdf"],
                  "outputs": ["out.pdf"]},
    "pages-foreign": {"args": QDF + ["--empty", "--pages", "acro-p.pdf", "1",
                                     "annots-variants.pdf", "1-3", "--", "out.pdf"],
                      "outputs": ["out.pdf"]},
    "pages-variants": {"args": QDF + ["annots-variants.pdf", "--pages", ".", "1-3,1-3", "--",
                                      "out.pdf"],
                       "outputs": ["out.pdf"]},
    "split": {"args": QDF + ["--split-pages", "acro-p.pdf", "out.pdf"],
              "outputs": ["out-1.pdf"]},
    "split-variants": {"args": QDF + ["--split-pages", "annots-variants.pdf", "out.pdf"],
                       "outputs": ["out-1.pdf", "out-2.pdf", "out-3.pdf"]},
    "overlay-rotate": {"args": QDF + ["rotate.pdf", "--overlay", "overlay.pdf", "--repeat=1",
                                      "--", "out.pdf"],
                       "outputs": ["out.pdf"]},
    "underlay-rotate": {"args": QDF + ["overlay.pdf", "--underlay", "rotate.pdf", "--",
                                       "out.pdf"],
                        "outputs": ["out.pdf"]},
    "flatten-rotation": {"args": QDF + ["--flatten-rotation", "rotate.pdf", "out.pdf"],
                         "outputs": ["out.pdf"]},
    "choice-appearance": {"args": QDF + ["--generate-appearances", "choice.pdf", "out.pdf"],
                          "outputs": ["out.pdf"]},
    "choice-json": {"args": ["--json", "--json-key=acroform", "choice.pdf"], "outputs": []},
    "orphan-widget-repeat": {"args": ["--static-id", "orphan-widget.pdf", "--pages", ".", "1",
                                      ".", "1", "--", "out.pdf"],
                             "outputs": ["out.pdf"]},
    "empty-indirect-annots-repeat": {"args": ["--static-id", "empty-indirect-annots.pdf",
                                              "--pages", ".", "1,1", "--", "out.pdf"],
                                     "outputs": ["out.pdf"]},
    "no-acroform-json": {"args": ["--json", "--json-key=acroform", "no-acroform.pdf"],
                         "outputs": []},
}


def main():
    qpdf = sys.argv[1]
    for name, data in INPUTS.items():
        (HERE / name).write_bytes(data)
    (HERE / "cases.json").write_text(json.dumps(CASES, indent=1) + "\n")
    for case, spec in CASES.items():
        with tempfile.TemporaryDirectory() as scratch:
            scratch = pathlib.Path(scratch)
            for name in INPUTS:
                shutil.copy(HERE / name, scratch / name)
            result = subprocess.run([qpdf, *spec["args"]], cwd=scratch, capture_output=True)
            (HERE / f"{case}.exit").write_text(f"{result.returncode}\n")
            (HERE / f"{case}.stdout").write_bytes(result.stdout)
            (HERE / f"{case}.stderr").write_bytes(result.stderr)
            for output in spec["outputs"]:
                shutil.copy(scratch / output, HERE / f"{case}.{output}")


if __name__ == "__main__":
    main()
