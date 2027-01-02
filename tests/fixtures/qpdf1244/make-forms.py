#!/usr/bin/env python3
"""Write the AcroForm fixtures (forms-*.pdf) that generate.py runs qpdf on.

Usage: python3 make-forms.py

Each file has one blank page, whose /Annots lists the widgets, and an /AcroForm whose
/Fields exercise one part of qpdf 12.4.4's field traversal
(`AcroForm::traverseField`, `libqpdf/QPDFAcroFormDocumentHelper.cc`).
"""
import pathlib

HERE = pathlib.Path(__file__).resolve().parent


WIDGET = "/Subtype /Widget /Rect [ 0 0 10 10 ]"


def write_pdf(name, fields, objects, annots=""):
    """Write a PDF whose objects start at 4; fields is the /Fields array and
    annots the page's /Annots array."""
    body = {
        1: "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [ %s ] >> >>" % fields,
        2: "<< /Type /Pages /Kids [ 3 0 R ] /Count 1 >>",
        3: "<< /Type /Page /Parent 2 0 R /MediaBox [ 0 0 612 792 ] /Resources << >>"
        " /Annots [ %s ] >>" % annots,
    }
    body.update(objects)
    out = bytearray(b"%PDF-1.7\n")
    offsets = {}
    for number in sorted(body):
        offsets[number] = len(out)
        out += b"%d 0 obj\n%s\nendobj\n" % (number, body[number].encode())
    size = max(body) + 1
    xref = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % size
    for number in range(1, size):
        if number in offsets:
            out += b"%010d 00000 n \n" % offsets[number]
        else:
            out += b"0000000000 00000 f \n"
    out += b"trailer << /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (size, xref)
    (HERE / name).write_bytes(out)


def main():
    # Objects that are neither fields nor annotations; a kid that fails is a
    # bad field, so the second mention of it is skipped. An unnamed field met
    # a second time becomes a bad field too.
    write_pdf(
        "forms-bad-fields.pdf",
        "4 0 R 5 0 R 7 0 R 7 0 R",
        {
            4: "<< /Foo 1 >>",
            5: "<< /T (p) /Kids [ 6 0 R 6 0 R ] >>",
            6: "<< /Parent 5 0 R /Foo 2 >>",
            7: "<< /FT /Tx /Kids [ ] >>",
        },
    )
    # Kids whose /Parent is not the field that lists them: a kid with two
    # parents, a /Parent whose kids lead back to the parent, and a /Parent
    # that is corrected.
    write_pdf(
        "forms-kid-parents.pdf",
        "4 0 R 5 0 R 7 0 R",
        {
            4: "<< /T (a) /Kids [ 6 0 R ] >>",
            5: "<< /T (b) /Kids [ 6 0 R ] >>",
            6: "<< /T (two) /Parent 5 0 R /FT /Tx %s >>" % WIDGET,
            7: "<< /T (c) /Kids [ 8 0 R 10 0 R ] >>",
            8: "<< /T (loop) /Parent 9 0 R /FT /Tx %s >>" % WIDGET,
            9: "<< /T (d) /Kids [ 7 0 R ] >>",
            10: "<< /T (fixed) /Parent 11 0 R /FT /Tx %s >>" % WIDGET,
            11: "<< /T (e) /Kids [ ] >>",
        },
        "6 0 R 8 0 R 10 0 R",
    )
    # A field tree deeper than qpdf traverses.
    objects = {}
    count = 103
    for index in range(count):
        number = 4 + index
        entries = ["/T (n%d)" % index]
        if index > 0:
            entries.append("/Parent %d 0 R" % (number - 1))
        if index < count - 1:
            entries.append("/Kids [ %d 0 R ]" % (number + 1))
        else:
            entries.append("/FT /Tx " + WIDGET)
        objects[number] = "<< %s >>" % " ".join(entries)
    write_pdf("forms-deep.pdf", "4 0 R", objects, "%d 0 R" % (3 + count))
    # A fully qualified name made of many long partial names, so both ends
    # of the truncated name stop before using every name.
    objects = {}
    count = 20
    for index in range(count):
        number = 4 + index
        entries = ["/T (%s)" % (chr(ord("a") + index) * 500)]
        if index > 0:
            entries.append("/Parent %d 0 R" % (number - 1))
        if index < count - 1:
            entries.append("/Kids [ %d 0 R ]" % (number + 1))
        else:
            entries.append("/FT /Tx " + WIDGET)
        objects[number] = "<< %s >>" % " ".join(entries)
    write_pdf("forms-long-names.pdf", "4 0 R", objects, "%d 0 R" % (3 + count))


if __name__ == "__main__":
    main()
