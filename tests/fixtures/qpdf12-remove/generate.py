#!/usr/bin/env python3
"""Write the --remove-* parity inputs and qpdf 12.4.3's outputs.

Usage: python3 generate.py <qpdf 12.4.3 binary>
"""
import json
import pathlib
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
CONTENT = b"BT /F1 12 Tf 72 720 Td (Hi) Tj ET"
METADATA = b"<x:xmpmeta xmlns:x='adobe:ns:meta/'/>"


def pdf(info_entries, extra_objects=(), info_body=None):
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R /Metadata 5 0 R /StructTreeRoot 6 0 R"
        + b" /MarkInfo << /Marked true >> /AcroForm 7 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792]"
        + b" /Resources << >> /Contents 4 0 R >>",
        None,
        None,
        b"<< /Type /StructTreeRoot >>",
        b"<< /Fields [] >>",
        info_body if info_body is not None else b"<< " + info_entries + b" >>",
    ]
    objects.extend(extra_objects)
    out = bytearray(b"%PDF-1.7\n")
    offsets = []
    for number, body in enumerate(objects, start=1):
        offsets.append(len(out))
        if number == 4:
            data = CONTENT
            out += b"4 0 obj\n<< /Length %d >>\nstream\n" % len(data) + data + b"\nendstream\nendobj\n"
        elif number == 5:
            data = METADATA
            out += (
                b"5 0 obj\n<< /Type /Metadata /Subtype /XML /Length %d >>\nstream\n" % len(data)
                + data
                + b"\nendstream\nendobj\n"
            )
        else:
            out += b"%d 0 obj\n" % number + body + b"\nendobj\n"
    xref = len(out)
    size = len(objects) + 1
    out += b"xref\n0 %d\n0000000000 65535 f \n" % size
    out += b"".join(b"%010d 00000 n \n" % offset for offset in offsets)
    out += b"trailer\n<< /Size %d /Root 1 0 R /Info 8 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (size, xref)
    return bytes(out)


INPUTS = {
    "in.pdf": pdf(b"/Title (Sample) /ModDate (D:20250101000000Z)"),
    "in-no-moddate.pdf": pdf(b"/Title (Sample)"),
    "in-indirect-moddate.pdf": pdf(b"/Title (Sample) /ModDate 9 0 R", [b"(D:20250101000000Z)"]),
    "in-info-not-dict.pdf": pdf(b"", info_body=b"42"),
}

CASES = {
    "remove-acroform": ["--remove-acroform", "in.pdf"],
    "remove-info": ["--remove-info", "in.pdf"],
    "remove-info-no-moddate": ["--remove-info", "in-no-moddate.pdf"],
    "remove-info-indirect-moddate": ["--remove-info", "in-indirect-moddate.pdf"],
    "remove-info-not-dict": ["--remove-info", "in-info-not-dict.pdf"],
    "remove-metadata": ["--remove-metadata", "in.pdf"],
    "remove-structure": ["--remove-structure", "in.pdf"],
    "remove-all-job-json": ["--job-json-file=remove-all.json"],
}

JOB = {
    "inputFile": "in.pdf",
    "outputFile": "out.pdf",
    "qdf": "",
    "staticId": "",
    "removeAcroform": "",
    "removeInfo": "",
    "removeMetadata": "",
    "removeStructure": "",
}


def main():
    qpdf = sys.argv[1]
    for name, data in INPUTS.items():
        (HERE / name).write_bytes(data)
    (HERE / "remove-all.json").write_text(json.dumps(JOB, indent=2) + "\n")
    for name, args in CASES.items():
        out = HERE / "out.pdf"
        if args[0].startswith("--job-json-file"):
            command = [qpdf, *args]
        else:
            command = [qpdf, "--qdf", "--static-id", *args, "out.pdf"]
        subprocess.run(command, cwd=HERE, check=True)
        out.rename(HERE / f"{name}.out.pdf")


if __name__ == "__main__":
    main()
