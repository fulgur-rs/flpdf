#!/usr/bin/env python3
"""Write the --jpeg-quality parity inputs and qpdf 12.4.3's results.

Usage: python3 generate.py <qpdf 12.4.3 binary>

Each case in cases.json is run in a scratch directory that holds copies of
the inputs. Its exit status, stdout and stderr and every output file are
stored next to this script.
"""
import json
import pathlib
import shutil
import subprocess
import sys
import tempfile
import zlib

HERE = pathlib.Path(__file__).resolve().parent
SIZE = 160


def pixels(components):
    out = bytearray()
    for y in range(SIZE):
        for x in range(SIZE):
            for c in range(components):
                out.append((x * (c + 1) + y * (3 - c % 3) + ((x * y) >> (c + 3))) & 0xFF)
    return bytes(out)


def image_pdf(colorspace, components, width=b"160", height=b"160"):
    data = zlib.compress(pixels(components), 9)
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 160 160]"
        + b" /Resources << /XObject << /Im1 5 0 R >> >> /Contents 4 0 R >>",
        None,
        None,
    ]
    content = b"q 160 0 0 160 0 0 cm /Im1 Do Q"
    out = bytearray(b"%PDF-1.7\n")
    offsets = []
    for number, body in enumerate(objects, start=1):
        offsets.append(len(out))
        if number == 4:
            out += b"4 0 obj\n<< /Length %d >>\nstream\n" % len(content) + content
            out += b"\nendstream\nendobj\n"
        elif number == 5:
            out += (
                b"5 0 obj\n<< /Type /XObject /Subtype /Image /Width " + width
                + b" /Height " + height + b" /ColorSpace /" + colorspace
                + b" /BitsPerComponent 8 /Filter /FlateDecode /Length %d >>\nstream\n" % len(data)
                + data
                + b"\nendstream\nendobj\n"
            )
        else:
            out += b"%d 0 obj\n" % number + body + b"\nendobj\n"
    xref = len(out)
    size = len(objects) + 1
    out += b"xref\n0 %d\n0000000000 65535 f \n" % size
    out += b"".join(b"%010d 00000 n \n" % offset for offset in offsets)
    out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (size, xref)
    return bytes(out)


INPUTS = {
    "rgb.pdf": image_pdf(b"DeviceRGB", 3),
    "gray.pdf": image_pdf(b"DeviceGray", 1),
    "cmyk.pdf": image_pdf(b"DeviceCMYK", 4),
    "real-width.pdf": image_pdf(b"DeviceGray", 1, width=b"4294967552.0"),
    "negative-width.pdf": image_pdf(b"DeviceGray", 1, width=b"-5"),
    "real-height.pdf": image_pdf(b"DeviceGray", 1, height=b"160.75"),
}

OPT = ["--static-id", "--optimize-images", "--verbose"]
CASES = {
    "rgb-q100": {"args": [*OPT, "--jpeg-quality=100", "rgb.pdf", "out.pdf"], "outputs": ["out.pdf"]},
    "rgb-q50": {"args": [*OPT, "--jpeg-quality=50", "rgb.pdf", "out.pdf"], "outputs": ["out.pdf"]},
    "rgb-q0": {"args": [*OPT, "--jpeg-quality=0", "rgb.pdf", "out.pdf"], "outputs": ["out.pdf"]},
    "gray-q10": {"args": [*OPT, "--jpeg-quality=10", "gray.pdf", "out.pdf"], "outputs": ["out.pdf"]},
    "cmyk-q30": {"args": [*OPT, "--jpeg-quality=30", "cmyk.pdf", "out.pdf"], "outputs": ["out.pdf"]},
    "real-height": {"args": [*OPT, "--jpeg-quality=75", "real-height.pdf", "out.pdf"],
                    "outputs": ["out.pdf"]},
    "from-dct": {"args": [*OPT, "--jpeg-quality=20", "rgb-dct.pdf", "out.pdf"], "outputs": ["out.pdf"]},
    "dct-default": {"args": [*OPT, "rgb-dct.pdf", "out.pdf"], "outputs": ["out.pdf"]},
    "job-json": {"args": ["--job-json-file=job.json"], "outputs": ["out.pdf"]},
    "job-json-bad": {"args": ["--job-json-file=job-bad.json"], "outputs": []},
    "real-width": {"args": [*OPT, "real-width.pdf", "out.pdf"], "outputs": []},
    "negative-width": {"args": [*OPT, "negative-width.pdf", "out.pdf"], "outputs": []},
    "quality-101": {"args": ["--jpeg-quality=101", "rgb.pdf", "out.pdf"], "outputs": []},
    "quality-negative": {"args": ["--jpeg-quality=-1", "rgb.pdf", "out.pdf"], "outputs": []},
    "quality-missing": {"args": ["--jpeg-quality", "rgb.pdf", "out.pdf"], "outputs": []},
}

JOBS = {
    "job.json": {"inputFile": "rgb.pdf", "outputFile": "out.pdf", "staticId": "",
                 "optimizeImages": "", "jpegQuality": "40"},
    "job-bad.json": {"inputFile": "rgb.pdf", "outputFile": "out.pdf", "jpegQuality": "x"},
}


def main():
    qpdf = sys.argv[1]
    for name, data in INPUTS.items():
        (HERE / name).write_bytes(data)
    for name, job in JOBS.items():
        (HERE / name).write_text(json.dumps(job, indent=1) + "\n")
    # An input whose image is already DCT-encoded, made by qpdf itself.
    subprocess.run([qpdf, "--static-id", "--optimize-images", "rgb.pdf", "rgb-dct.pdf"],
                   cwd=HERE, check=True)
    (HERE / "cases.json").write_text(json.dumps(CASES, indent=1) + "\n")
    inputs = [*INPUTS, *JOBS, "rgb-dct.pdf"]
    for case, spec in CASES.items():
        with tempfile.TemporaryDirectory() as scratch:
            scratch = pathlib.Path(scratch)
            for name in inputs:
                shutil.copy(HERE / name, scratch / name)
            result = subprocess.run([qpdf, *spec["args"]], cwd=scratch, capture_output=True)
            (HERE / f"{case}.exit").write_text(f"{result.returncode}\n")
            (HERE / f"{case}.stdout").write_bytes(result.stdout)
            (HERE / f"{case}.stderr").write_bytes(result.stderr)
            for output in spec["outputs"]:
                shutil.copy(scratch / output, HERE / f"{case}.{output}")


if __name__ == "__main__":
    main()
