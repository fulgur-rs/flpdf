#!/usr/bin/env python3
"""Write the one-element /Filter array parity inputs and qpdf 12.4.3's results.

Usage: python3 generate.py <qpdf 12.4.3 binary>

The input's streams are compressed at zlib level 1, so qpdf's default
compression (level 6 here, or 9 with --compression-level=9) would change
their bytes if it re-encoded them. Each case in cases.json is run in a
scratch directory holding a copy of the input; its exit status, stdout,
stderr and output file are stored next to this script.
"""
import json
import pathlib
import shutil
import subprocess
import sys
import tempfile
import zlib

HERE = pathlib.Path(__file__).resolve().parent
CONTENT = b"BT /F1 12 Tf 72 720 Td (Hello, one-element filter arrays) Tj ET\n" * 8

FILTERS = [
    b"[/FlateDecode]",
    b"[/Fl]",
    b"[11 0 R]",
    b"12 0 R",
    b"[/FlateDecode /FlateDecode]",
    b"[]",
    b"/FlateDecode",
]


def build():
    objects = {
        1: b"<< /Type /Catalog /Pages 2 0 R >>",
        2: b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >>"
        + b" /Contents [" + b" ".join(b"%d 0 R" % (4 + i) for i in range(len(FILTERS))) + b"] >>",
        11: b"/FlateDecode",
        12: b"[/FlateDecode]",
    }
    streams = {}
    for i, filter_value in enumerate(FILTERS):
        data = zlib.compress(CONTENT, 1)
        if filter_value == b"[/FlateDecode /FlateDecode]":
            data = zlib.compress(data, 1)
        if filter_value == b"[]":
            data = CONTENT
        streams[4 + i] = (filter_value, data)
    out = bytearray(b"%PDF-1.7\n")
    offsets = {}
    for number in range(1, 13):
        offsets[number] = len(out)
        if number in streams:
            filter_value, data = streams[number]
            out += b"%d 0 obj\n<< /Filter %s /Length %d >>\nstream\n" % (number, filter_value, len(data))
            out += data + b"\nendstream\nendobj\n"
        else:
            out += b"%d 0 obj\n" % number + objects[number] + b"\nendobj\n"
    xref = len(out)
    out += b"xref\n0 13\n0000000000 65535 f \n"
    out += b"".join(b"%010d 00000 n \n" % offsets[n] for n in range(1, 13))
    out += b"trailer\n<< /Size 13 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % xref
    return bytes(out)


CASES = {
    "default": ["--static-id", "in.pdf", "out.pdf"],
    "level-9": ["--static-id", "--compression-level=9", "in.pdf", "out.pdf"],
    "recompress": ["--static-id", "--recompress-flate", "--compression-level=9", "in.pdf", "out.pdf"],
    "object-streams": ["--static-id", "--object-streams=generate", "in.pdf", "out.pdf"],
    "qdf": ["--static-id", "--qdf", "in.pdf", "out.pdf"],
    "linearize": ["--static-id", "--linearize", "in.pdf", "out.pdf"],
}


def main():
    qpdf = sys.argv[1]
    (HERE / "in.pdf").write_bytes(build())
    (HERE / "cases.json").write_text(json.dumps(CASES, indent=1) + "\n")
    for case, args in CASES.items():
        with tempfile.TemporaryDirectory() as scratch:
            scratch = pathlib.Path(scratch)
            shutil.copy(HERE / "in.pdf", scratch / "in.pdf")
            result = subprocess.run([qpdf, *args], cwd=scratch, capture_output=True)
            (HERE / f"{case}.exit").write_text(f"{result.returncode}\n")
            (HERE / f"{case}.stdout").write_bytes(result.stdout)
            (HERE / f"{case}.stderr").write_bytes(result.stderr)
            shutil.copy(scratch / "out.pdf", HERE / f"{case}.out.pdf")


if __name__ == "__main__":
    main()
