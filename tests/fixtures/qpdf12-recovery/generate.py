#!/usr/bin/env python3
"""Generate damaged PDFs for qpdf 12.4.3 recovery parity tests.

Usage: generate.py OUTDIR [QPDF]

Writes each case as OUTDIR/<name>.pdf. With QPDF (a qpdf 12.4.3 binary),
also writes OUTDIR/<name>.out holding `qpdf --check <name>.pdf` run from
OUTDIR: the exit code on the first line, then stdout, then stderr.
"""

import os
import subprocess
import sys

PAGES = b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"
PAGE = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> >>"


def obj(number, body):
    return b"%d 0 obj\n%s\nendobj\n" % (number, body)


def xref_stream_pdf(
    w=b"[1 2 1]",
    size=b"/Size 5",
    index=b"",
    entries=None,
    extra=b"",
    objects=None,
):
    """A file whose only cross-reference section is an xref stream."""
    out = b"%PDF-1.5\n"
    offsets = {}
    objects = objects or [
        (1, b"<< /Type /Catalog /Pages 2 0 R >>"),
        (2, PAGES),
        (3, PAGE),
    ]
    for number, body in objects:
        offsets[number] = len(out)
        out += obj(number, body)
    xref_number = max(offsets) + 1
    xref_offset = len(out)
    offsets[xref_number] = xref_offset
    if entries is None:
        data = b"\x00\x00\x00\xff"
        for number in range(1, xref_number + 1):
            data += bytes([1]) + offsets[number].to_bytes(2, "big") + b"\x00"
    else:
        data = entries(offsets)
    dictionary = b"<< /Type /XRef /W %s %s %s /Root 1 0 R /Length %d %s>>" % (
        w,
        size,
        index,
        len(data),
        extra,
    )
    out += b"%d 0 obj\n%s\nstream\n%s\nendstream\nendobj\n" % (
        xref_number,
        dictionary,
        data,
    )
    out += b"startxref\n%d\n%%%%EOF\n" % xref_offset
    return out


def damaged_pdf(objects, trailer=None):
    """A classic file whose xref is missing, so qpdf reconstructs it."""
    out = b"%PDF-1.4\n"
    for number, body in objects:
        out += obj(number, body)
    if trailer is not None:
        out += b"trailer\n" + trailer + b"\n"
    out += b"startxref\n999999\n%%EOF\n"
    return out


def standard(objects_extra=()):
    return [
        (1, b"<< /Type /Catalog /Pages 2 0 R >>"),
        (2, PAGES),
        (3, PAGE),
    ] + list(objects_extra)


def object_stream_pdf(header, first=None, members=b"<< /A 1 >> << /B 2 >>"):
    """An xref-stream file whose objects 5 and 6 live in object stream 4."""
    head = header
    if first is None:
        first = len(head) + 1
    payload = head + b" " + members
    objects = standard(
        [(4, b"<< /Type /ObjStm /N 2 /First %d /Length %d >>\nstream\n%s\nendstream"
          % (first, len(payload), payload))]
    )

    def entries(offsets):
        data = b"\x00\x00\x00\xff"
        for number in range(1, 5):
            data += bytes([1]) + offsets[number].to_bytes(2, "big") + b"\x00"
        data += b"\x02\x00\x04\x00" + b"\x02\x00\x04\x01"
        data += bytes([1]) + offsets[7].to_bytes(2, "big") + b"\x00"
        return data

    out = b"%PDF-1.5\n"
    offsets = {}
    for number, body in objects:
        offsets[number] = len(out)
        out += obj(number, body)
    offsets[7] = len(out)
    data = entries(offsets)
    out += (
        b"7 0 obj\n<< /Type /XRef /W [1 2 1] /Size 8 /Root 1 0 R /Length %d >>\n"
        b"stream\n%s\nendstream\nendobj\n" % (len(data), data)
    )
    out += b"startxref\n%d\n%%%%EOF\n" % offsets[7]
    return out


def compressed_entry_pdf(stream_number):
    """An xref stream that puts unused object 4 in object stream `stream_number`."""
    objects = standard([(4, b"<< >>")])

    def entries(offsets):
        data = b"\x00\x00\x00\xff"
        for number in range(1, 4):
            data += bytes([1]) + offsets[number].to_bytes(2, "big") + b"\x00"
        data += b"\x02" + stream_number.to_bytes(2, "big") + b"\x00"
        data += bytes([1]) + offsets[5].to_bytes(2, "big") + b"\x00"
        return data

    return xref_stream_pdf(size=b"/Size 6", entries=entries, objects=objects)


def many_kids(count):
    kids = b" ".join(b"%d 0 R" % (n + 3) for n in range(count))
    objects = [
        (1, b"<< /Type /Catalog /Pages 2 0 R >>"),
        (2, b"<< /Type /Pages /Kids [%s] /Count %d /MediaBox [0 0 612 792] >>" % (kids, count)),
    ]
    objects += [(n + 3, b"<< /Parent 2 0 R /Resources << >> >>") for n in range(count)]
    return damaged_pdf(objects, b"<< /Size %d /Root 1 0 R >>" % (count + 3))


def deleted_by_newer_section_pdf():
    """Two xref streams; the newer one marks object 4 free."""
    out = b"%PDF-1.5\n"
    offsets = {}
    for number, body in standard([(4, b"<< >>")]):
        offsets[number] = len(out)
        out += obj(number, body)
    older = len(out)
    data = b"\x00\x00\x00\xff"
    for number in range(1, 5):
        data += bytes([1]) + offsets[number].to_bytes(2, "big") + b"\x00"
    data += bytes([1]) + older.to_bytes(2, "big") + b"\x00"
    out += (
        b"5 0 obj\n<< /Type /XRef /W [1 2 1] /Size 6 /Root 1 0 R /Length %d >>\n"
        b"stream\n%s\nendstream\nendobj\n" % (len(data), data)
    )
    newer = len(out)
    data = b"\x00\x00\x00\x00" + bytes([1]) + newer.to_bytes(2, "big") + b"\x00"
    out += (
        b"6 0 obj\n<< /Type /XRef /W [1 2 1] /Size 7 /Index [4 1 6 1] /Prev %d "
        b"/Root 1 0 R /Length %d >>\nstream\n%s\nendstream\nendobj\n"
        % (older, len(data), data)
    )
    out += b"startxref\n%d\n%%%%EOF\n" % newer
    return out


def classic_pdf(trailer_extra=b""):
    """A file with one classic cross-reference table."""
    out = b"%PDF-1.4\n"
    offsets = []
    for number, body in standard():
        offsets.append(len(out))
        out += obj(number, body)
    xref = len(out)
    out += b"xref\n0 4\n0000000000 65535 f \n"
    out += b"".join(b"%010d 00000 n \n" % offset for offset in offsets)
    out += b"trailer\n<< /Size 4 /Root 1 0 R %s>>\n" % trailer_extra
    out += b"startxref\n%d\n%%%%EOF\n" % xref
    return out


def outline_pdf(items):
    """A sound file whose catalog has /Outlines 4 0 R and the given items."""
    out = b"%PDF-1.4\n"
    objects = [
        (1, b"<< /Type /Catalog /Pages 2 0 R /Outlines 4 0 R >>"),
        (2, PAGES),
        (3, PAGE),
    ] + items
    offsets = []
    for number, body in objects:
        offsets.append(len(out))
        out += obj(number, body)
    xref = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    out += b"".join(b"%010d 00000 n \n" % offset for offset in offsets)
    out += b"trailer\n<< /Size %d /Root 1 0 R >>\n" % (len(objects) + 1)
    out += b"startxref\n%d\n%%%%EOF\n" % xref
    return out


def late_startxref_pdf(catalog=b"<< /Type /Catalog /Pages 2 0 R >>", startxref=None):
    """A classic file whose startxref sits more than 1054 bytes before EOF."""
    out = b"%PDF-1.4\n"
    offsets = []
    objects = [(1, catalog), (2, PAGES), (3, PAGE)]
    for number, body in objects:
        offsets.append(len(out))
        out += obj(number, body)
    xref = len(out)
    out += b"xref\n0 4\n0000000000 65535 f \n"
    out += b"".join(b"%010d 00000 n \n" % offset for offset in offsets)
    out += b"trailer\n<< /Size 4 /Root 1 0 R >>\n"
    out += b"startxref\n%s\n%%%%EOF\n" % (b"%d" % xref if startxref is None else startxref)
    out += b"% padding padding padding padding padding padding\n" * 30
    return out


def noisy_objects(count, first):
    return [(first + n, b"<< /A 1 >>\nfoo") for n in range(count)]


CASES = {
    # qpdf 12.4.3 Objects::processXRefW
    "xref-w-short": xref_stream_pdf(w=b"[1 2]"),
    "xref-w-negative": xref_stream_pdf(w=b"[1 -2 1]"),
    "xref-w-too-large": xref_stream_pdf(w=b"[1 9 1]"),
    "xref-w-zero": xref_stream_pdf(w=b"[0 0 0]"),
    # Objects::processXRefSize
    "xref-size-negative": xref_stream_pdf(size=b"/Size -1"),
    "xref-size-too-large": xref_stream_pdf(size=b"/Size 2147483647"),
    # Objects::processXRefIndex
    "xref-index-odd": xref_stream_pdf(index=b"/Index [0]"),
    "xref-index-not-integer": xref_stream_pdf(index=b"/Index [0 /Five]"),
    "xref-index-zero-count": xref_stream_pdf(index=b"/Index [0 0]"),
    "xref-index-too-many": xref_stream_pdf(index=b"/Index [2147483000 1000]"),
    "xref-index-negative-id": xref_stream_pdf(index=b"/Index [-1 5]"),
    "xref-index-large-id": xref_stream_pdf(index=b"/Index [3000000000 5]"),
    "xref-index-not-array": xref_stream_pdf(index=b"/Index (0 5)"),
    # Objects::insertXrefEntry
    "xref-self-referential-objstm": compressed_entry_pdf(4),
    "xref-objstm-id-too-large": compressed_entry_pdf(60000),
    # Objects::resolveObjectsInStream header checks
    "objstm-contains-itself": object_stream_pdf(b"4 0 6 11"),
    "objstm-invalid-id": object_stream_pdf(b"0 0 6 11"),
    "objstm-offset-not-increasing": object_stream_pdf(b"5 11 6 0"),
    "objstm-negative-first": object_stream_pdf(b"5 0 6 11", first=-5),
    # Objects::reconstruct_xref
    "reconstruct-no-trailer": damaged_pdf(standard()),
    "reconstruct-trailer-without-root": damaged_pdf(standard(), b"<< /Size 4 >>"),
    "reconstruct-impossibly-large-id": damaged_pdf(
        standard([(99999999, b"<< >>")]), b"<< /Size 4 /Root 1 0 R >>"
    ),
    "reconstruct-too-many-large-ids": damaged_pdf(
        standard([(99999999 + n, b"<< >>") for n in range(1001)]),
        b"<< /Size 4 /Root 1 0 R >>",
    ),
    "reconstruct-long-token": damaged_pdf(standard())
    .replace(b"1 0 obj", b"/" + b"a" * 300 + b"\n1 0 obj", 1)
    .replace(b"startxref", b"trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref", 1),
    "xref-w-implicit-type": xref_stream_pdf(
        w=b"[0 2 1]",
        entries=lambda offsets: b"\x00\x00\x00"
        + b"".join(offsets[n].to_bytes(2, "big") + b"\x00" for n in range(1, 5)),
    ),
    "xref-deleted-by-newer-section": deleted_by_newer_section_pdf(),
    "reconstruct-candidate-prev-fails": xref_stream_pdf(extra=b"/Prev 3 ").replace(
        b"startxref\n", b"startxref\n9", 1
    ),
    "xref-entry-id-too-large": xref_stream_pdf(
        index=b"/Index [0 5 5000 1]",
        entries=lambda offsets: b"\x00\x00\x00\xff"
        + b"".join(b"\x01" + offsets[n].to_bytes(2, "big") + b"\x00" for n in range(1, 5))
        + b"\x01\x00\x09\x00",
    ),
    "reconstruct-two-xref-candidates": damaged_pdf(
        standard(
            [
                (5, b"<< /Type /XRef /Size 0 /W [1 2 1] /Length 0 >>\nstream\n\nendstream"),
                (4, b"<< /Type /XRef /Size 0 /W [1 2 1] /Length 0 >>\nstream\n\nendstream"),
            ]
        )
    ),
    "objstm-id-too-large": object_stream_pdf(b"99999 0 6 11"),
    "reconstruct-too-many-object-warnings": damaged_pdf(standard(noisy_objects(1001, 4))),
    "reconstruct-too-many-before-xref-candidate": damaged_pdf(
        standard(
            noisy_objects(1001, 4)
            + [(1005, b"<< /Type /XRef /Size 5 /W [1 2 1] /Length 0 >>\nstream\n\nendstream")]
        )
    ),
    # Objects::read_xref seeks to a negative /Prev; processXRefStream
    # checks that an xref stream's /Prev is an integer
    "classic-prev-negative": classic_pdf(b"/Prev -1 "),
    "xref-stream-prev-negative": xref_stream_pdf(extra=b"/Prev -5 "),
    "xref-stream-prev-not-integer": xref_stream_pdf(extra=b"/Prev /X "),
    # Pages::getAllPagesInternal on a reconstructed file
    "pages-reconstructed-too-many-kid-errors": damaged_pdf(
        [
            (1, b"<< /Type /Catalog /Pages 2 0 R >>"),
            (2, b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>"),
            (3, PAGE),
            (4, b"<< /Parent 2 0 R /Annots 7 /Resources << >> >>"),
        ],
        b"<< /Size 5 /Root 1 0 R >>",
    ),
    "pages-shared-kids-array": damaged_pdf(
        [
            (1, b"<< /Type /Catalog /Pages 2 0 R >>"),
            (2, b"<< /Type /Pages /Kids [5 0 R 6 0 R] /Count 2 >>"),
            (3, PAGE),
            (4, b"[3 0 R]"),
            (5, b"<< /Type /Pages /Parent 2 0 R /Kids 4 0 R /Count 1 >>"),
            (6, b"<< /Type /Pages /Parent 2 0 R /Kids 4 0 R /Count 1 >>"),
        ],
        b"<< /Size 7 /Root 1 0 R >>",
    ),
    "pages-reconstructed-too-many-warnings": many_kids(1001),
    # QPDFOutlineDocumentHelper::validate and the QPDFOutlineObjectHelper
    # constructor, run by doCheck
    "outlines-child-sibling-loop": outline_pdf(
        [
            (4, b"<< /Type /Outlines /First 5 0 R >>"),
            (5, b"<< /Title (a) /First 6 0 R >>"),
            (6, b"<< /Title (b) /Next 7 0 R >>"),
            (7, b"<< /Title (c) /Next 6 0 R >>"),
        ]
    ),
    # qpdf 12.4.3 reconstruct_xref's late startxref step
    "late-startxref": late_startxref_pdf(),
    "late-startxref-catalog-without-type": late_startxref_pdf(catalog=b"<< /Pages 2 0 R >>"),
    "late-startxref-pages-not-dictionary": late_startxref_pdf(
        catalog=b"<< /Type /Catalog /Pages 9 0 R >>"
    ),
    "late-startxref-no-root": late_startxref_pdf().replace(b"/Root 1 0 R", b"/Rot 1 0 R "),
    "late-startxref-zero": late_startxref_pdf(startxref=b"0"),
    "late-startxref-negative": late_startxref_pdf(startxref=b"-5"),
    "late-startxref-overflow": late_startxref_pdf(startxref=b"99999999999999999999"),
    "late-startxref-not-xref": late_startxref_pdf(startxref=b"9"),
    "late-startxref-past-end": late_startxref_pdf(startxref=b"999999"),
    # qpdf's issue-150.pdf: an xref stream qpdf cannot parse is not cached,
    # so reconstruction reads it again and sees its offset of 0.
    "reconstruct-unparsable-xref-stream": (
        b"00008 0 obj<</Type/XRef/Filter/Fl/DecodeParms<</Columns 9900000000000000000"
        b"/Predictor 12>>/W[0 2 0]/Size 0>>stream\nx\x9cc0endobj\nstartxref\n4"
    ),
    "late-startxref-before-last-object": late_startxref_pdf().replace(
        b"%%EOF\n", b"%%EOF\n4 0 obj\n1\nendobj\n", 1
    ),
    "outlines-top-level-item-seen-as-child": outline_pdf(
        [
            (4, b"<< /Type /Outlines /First 5 0 R >>"),
            (5, b"<< /Title (a) /First 6 0 R /Next 6 0 R >>"),
            (6, b"<< /Title (b) >>"),
        ]
    ),
    "outlines-direct-child": outline_pdf(
        [
            (4, b"<< /Type /Outlines /First 5 0 R >>"),
            (5, b"<< /Title (a) /First << /Title (b) >> >>"),
        ]
    ),
    "outlines-child-loops-to-ancestor": outline_pdf(
        [
            (4, b"<< /Type /Outlines /First 5 0 R >>"),
            (5, b"<< /Title (a) /First 6 0 R >>"),
            (6, b"<< /Title (b) /First 5 0 R >>"),
        ]
    ),
}


def main():
    outdir = sys.argv[1]
    qpdf = sys.argv[2] if len(sys.argv) > 2 else None
    os.makedirs(outdir, exist_ok=True)
    for name, data in CASES.items():
        with open(os.path.join(outdir, name + ".pdf"), "wb") as f:
            f.write(data)
        if qpdf:
            result = subprocess.run(
                [qpdf, "--check", name + ".pdf"], cwd=outdir, capture_output=True
            )
            with open(os.path.join(outdir, name + ".out"), "wb") as f:
                f.write(b"%d\n" % result.returncode + result.stdout + result.stderr)


if __name__ == "__main__":
    main()
