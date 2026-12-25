#!/usr/bin/env bash
set -euo pipefail

# Regenerate all golden reference outputs under tests/golden/references/.
# Also regenerates derived fixtures under tests/fixtures/compat/ if they don't exist.
#
# Requirements: qpdf 11.9.0 (exact version) installed on PATH — golden bytes
# are tied to a specific upstream zlib/encoder flavour so a different qpdf
# would silently drift the references. One golden is produced through the
# qpdf C++ API rather than the CLI, so the pinned qpdf *source* tree is also
# required; install it with scripts/fetch-qpdf-source.sh (--print-path never
# clones and fails when the cache is absent).
# Usage: bash tests/golden/regenerate.sh

ROOT="$(git rev-parse --show-toplevel)"
FIX="$ROOT/tests/fixtures/compat"
REF="$ROOT/tests/golden/references"

REQUIRED_QPDF_VERSION="11.9.0"

echo "=== qpdf version ==="
ACTUAL_QPDF_VERSION="$(qpdf --version | head -1 | awk '{print $3}')"
echo "qpdf version $ACTUAL_QPDF_VERSION (required: $REQUIRED_QPDF_VERSION)"
if [[ "$ACTUAL_QPDF_VERSION" != "$REQUIRED_QPDF_VERSION" ]]; then
    echo "ERROR: qpdf $REQUIRED_QPDF_VERSION is required for byte-stable golden" >&2
    echo "       outputs; got $ACTUAL_QPDF_VERSION. Install the required version" >&2
    echo "       or bump tests/golden/README.md and re-bless the matrix." >&2
    exit 1
fi
echo ""

# The C++ API golden below needs the pinned source tree, not just the binary.
# Check it up front so a missing cache fails here with a fixable message
# instead of part-way through generation.
if ! "$ROOT/scripts/fetch-qpdf-source.sh" --print-path >/dev/null 2>&1; then
    echo "ERROR: the pinned qpdf source tree is required for the C++ API golden" >&2
    echo "       but is not installed. Run scripts/fetch-qpdf-source.sh first." >&2
    exit 1
fi

# ---------------------------------------------------------------------------
# Phase 1: Derive new fixtures from existing base fixtures (skip if present)
# ---------------------------------------------------------------------------

if [[ ! -f "$FIX/linearized-one-page.pdf" ]]; then
    echo "Generating linearized-one-page.pdf ..."
    qpdf --linearize --warning-exit-0 "$FIX/one-page.pdf" "$FIX/linearized-one-page.pdf"
else
    echo "Skipping linearized-one-page.pdf (already exists)"
fi

if [[ ! -f "$FIX/linearized-two-page.pdf" ]]; then
    echo "Generating linearized-two-page.pdf ..."
    qpdf --linearize --static-id --warning-exit-0 \
        "$FIX/two-page.pdf" "$FIX/linearized-two-page.pdf"
else
    echo "Skipping linearized-two-page.pdf (already exists)"
fi

if [[ ! -f "$FIX/compressed-metadata.pdf" ]]; then
    echo "Generating compressed-metadata.pdf ..."
    python3 - "$FIX/compressed-metadata.pdf" <<'PY'
import sys
import zlib

xmp = (b'<?xpacket begin="\xef\xbb\xbf"?><x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF '
       b'xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description '
       b'rdf:about=""/></rdf:RDF></x:xmpmeta><?xpacket end="w"?>')
compressed = zlib.compress(xmp)
objects = [
    b'1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Metadata 4 0 R >>\nendobj\n',
    b'2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n',
    b'3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\n',
    (f'4 0 obj\n<< /Type /Metadata /Subtype /XML /Filter /FlateDecode /Length {len(compressed)} >>\nstream\n'.encode()
     + compressed + b'\nendstream\nendobj\n'),
]
pdf = bytearray(b'%PDF-1.7\n')
offsets = []
for obj in objects:
    offsets.append(len(pdf))
    pdf.extend(obj)
xref = len(pdf)
pdf.extend(b'xref\n0 5\n0000000000 65535 f \n')
for offset in offsets:
    pdf.extend(f'{offset:010} 00000 n \n'.encode())
pdf.extend(f'trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n'.encode())
open(sys.argv[1], 'wb').write(pdf)
PY
else
    echo "Skipping compressed-metadata.pdf (already exists)"
fi

if [[ ! -f "$FIX/pdfa-1b.pdf" || ! -f "$FIX/pdfa-2b.pdf" || ! -f "$FIX/pdfa-3b.pdf" ]]; then
    echo "Generating synthetic PDF/A preservation fixtures ..."
    python3 "$ROOT/scripts/generate-pdfa-preservation-fixtures.py" "$FIX"
fi

if [[ ! -f "$FIX/encrypted-r4-three-page.pdf" ]]; then
    echo "Generating encrypted-r4-three-page.pdf ..."
    qpdf --encrypt "" "" 128 --use-aes=y -- --warning-exit-0 \
        "$FIX/three-page.pdf" "$FIX/encrypted-r4-three-page.pdf"
else
    echo "Skipping encrypted-r4-three-page.pdf (already exists)"
fi

if [[ ! -f "$FIX/encrypted-recovered-eol-valid.pdf" || \
      ! -f "$FIX/encrypted-recovered-eol.pdf" ]]; then
    echo "Generating encrypted-recovered-eol.pdf ..."
    TMPDIR_ENC_EOL="$(mktemp -d)"
    trap 'rm -rf "$TMPDIR_ENC_EOL"' EXIT
    python3 - "$TMPDIR_ENC_EOL/plain.pdf" <<'PY'
import sys

payload = b"q\n" + (b" " * 12341) + b"Q\n"
assert len(payload) == 12345

def obj(number, body):
    return b"%d 0 obj\n" % number + body + b"\nendobj\n"

objects = [
    obj(1, b"<< /Type /Catalog /Pages 2 0 R >>"),
    obj(2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
    obj(
        3,
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
        b"/Resources << >> /Contents 4 0 R >>",
    ),
    obj(
        4,
        b"<< /Length 12345 >>\nstream\n"
        + payload
        + b"\nendstream",
    ),
]
body = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n"
offsets = []
for object_bytes in objects:
    offsets.append(len(body))
    body += object_bytes
xref_offset = len(body)
body += b"xref\n0 5\n0000000000 65535 f \n"
for offset in offsets:
    body += b"%010d 00000 n \n" % offset
body += (
    b"trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n"
    % xref_offset
)
open(sys.argv[1], "wb").write(body)
PY
    qpdf --object-streams=disable --stream-data=preserve \
        --newline-before-endstream \
        --static-id --static-aes-iv \
        --encrypt "" "" 128 --use-aes=y --force-V4 -- \
        --warning-exit-0 \
        "$TMPDIR_ENC_EOL/plain.pdf" "$TMPDIR_ENC_EOL/encrypted.pdf"
    cp -f "$TMPDIR_ENC_EOL/encrypted.pdf" \
        "$FIX/encrypted-recovered-eol-valid.pdf"
    python3 - "$TMPDIR_ENC_EOL/encrypted.pdf" "$FIX/encrypted-recovered-eol.pdf" <<'PY'
import sys

source = open(sys.argv[1], "rb").read()
needle = b"/Length 12368"
replacement = b"/Length 9 0 R"
assert len(needle) == len(replacement)
assert source.count(needle) == 1
open(sys.argv[2], "wb").write(source.replace(needle, replacement, 1))
PY
    trap - EXIT
    rm -rf "$TMPDIR_ENC_EOL"
else
    echo "Skipping encrypted-recovered-eol.pdf (already exists)"
fi

# ObjStm-bearing input (flpdf-zbf9): a cross-reference-stream + object-stream
# input, used to verify the linearized writer drops the source's structural
# containers (/Type /ObjStm, /Type /XRef) instead of leaking them.
if [[ ! -f "$FIX/three-page-objstm.pdf" ]]; then
    echo "Generating three-page-objstm.pdf ..."
    qpdf --object-streams=generate --warning-exit-0 \
        "$FIX/three-page.pdf" "$FIX/three-page-objstm.pdf"
else
    echo "Skipping three-page-objstm.pdf (already exists)"
fi

# C++ API mutation golden (flpdf-kirsw): the CLI cannot retain 1 0 while
# replacing 1 1, so this fixture is generated by the pinned qpdf C++ API.
echo "Generating removed-source-container-preserve-qpdf-api.pdf.hex ..."
"$ROOT/scripts/generate-qpdf-api-golden.sh" \
    "$FIX/three-page-objstm.pdf" \
    "$FIX/removed-source-container-preserve-qpdf-api.pdf.hex"

if [[ ! -f "$FIX/attachment-two-page.pdf" ]]; then
    echo "Generating attachment-two-page.pdf ..."
    # 1) Create a private temp directory (avoids the world-writable /tmp
    #    symlink-attack surface) and use a stable basename inside it.
    # 2) qpdf's --key / --filename force the embedded attachment metadata
    #    names regardless of the source path's directory.
    # 3) --static-id on the main qpdf invocation pins the trailer /ID so
    #    the output is byte-stable across runs (without it qpdf seeds the
    #    /ID from time and file metadata).
    TMPDIR_ATT="$(mktemp -d)"
    TMPFILE="$TMPDIR_ATT/attachment.txt"
    trap 'rm -rf "$TMPDIR_ATT"' EXIT
    printf "This is a small text attachment for PDF fixture testing.\nGenerated by flpdf test corpus setup.\n" \
        > "$TMPFILE"
    qpdf --add-attachment "$TMPFILE" \
        --key=attachment.txt \
        --filename=attachment.txt \
        --creationdate=D:20260101000000Z \
        --moddate=D:20260101000000Z \
        -- --warning-exit-0 --static-id \
        "$FIX/two-page.pdf" "$FIX/attachment-two-page.pdf"
    trap - EXIT
    rm -rf "$TMPDIR_ATT"
else
    echo "Skipping attachment-two-page.pdf (already exists)"
fi

if [[ ! -f "$FIX/lone-flate-l9.pdf" ]]; then
    echo "Generating lone-flate-l9.pdf ..."
    # A single-page PDF whose content stream is large enough that zlib level 9
    # and level 6 produce DIFFERENT compressed bytes (a tiny stream would not,
    # giving a false-green parity test). The content is fully deterministic
    # (no RNG). qpdf re-encodes it to a lone /FlateDecode at level 9; flpdf must
    # PRESERVE those bytes verbatim (qpdf's default), so re-encoding at level 6
    # would diverge. --object-streams=disable keeps the content stream as an
    # individual body object (classic xref, no ObjStm) so the parity is direct.
    TMPDIR_L9="$(mktemp -d)"
    trap 'rm -rf "$TMPDIR_L9"' EXIT
    python3 - "$TMPDIR_L9/raw.pdf" <<'PY'
import sys
ops = b""
for i in range(600):
    ops += b"%d %d %d %d re f\n" % (i % 500, (i * 7) % 700, (i * 3) % 40 + 5, (i * 5) % 40 + 5)
def obj(n, body): return b"%d 0 obj\n" % n + body + b"\nendobj\n"
o1 = obj(1, b"<< /Type /Catalog /Pages 2 0 R >>")
o2 = obj(2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
o3 = obj(3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> /Contents 4 0 R >>")
o4 = obj(4, b"<< /Length %d >>\nstream\n" % len(ops) + ops + b"\nendstream")
body = b"%PDF-1.4\n"
offsets = []
for o in (o1, o2, o3, o4):
    offsets.append(len(body)); body += o
xref_pos = len(body)
body += b"xref\n0 5\n0000000000 65535 f \n"
for off in offsets:
    body += b"%010d 00000 n \n" % off
body += b"trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % xref_pos
open(sys.argv[1], "wb").write(body)
PY
    qpdf --recompress-flate --compression-level=9 --object-streams=disable \
        --stream-data=compress --static-id --warning-exit-0 \
        "$TMPDIR_L9/raw.pdf" "$FIX/lone-flate-l9.pdf"
    trap - EXIT
    rm -rf "$TMPDIR_L9"
else
    echo "Skipping lone-flate-l9.pdf (already exists)"
fi

if [[ ! -f "$FIX/shared-stream-objstm.pdf" ]]; then
    echo "Generating shared-stream-objstm.pdf ..."
    # 2-page PDF where page 0 shares with page 1 BOTH an ObjStm-eligible font
    # dict (obj 5) AND an ObjStm-ineligible image XObject stream (obj 6). The
    # eligible dict packs into a first-half container; the ineligible stream
    # stays a plain first-half object numbered BEFORE the container. Exercises
    # flpdf-ihb.2: folded shared-hint order must match physical object number.
    python3 - "$FIX/shared-stream-objstm.pdf" <<'PY'
import sys
def obj(n, body): return b"%d 0 obj\n" % n + body + b"\nendobj\n"
img = b"\xff"
c0 = b"BT /F1 12 Tf 100 700 Td (Page0) Tj ET\nq 1 0 0 1 0 0 cm /Im0 Do Q\n"
c1 = b"BT /F1 12 Tf 100 700 Td (Page1) Tj ET\nq 1 0 0 1 0 0 cm /Im0 Do Q\n"
res = b"<< /Font << /F1 5 0 R >> /XObject << /Im0 6 0 R >> >>"
o1 = obj(1, b"<< /Type /Catalog /Pages 2 0 R >>")
o2 = obj(2, b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>")
o3 = obj(3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources " + res + b" /Contents 7 0 R >>")
o4 = obj(4, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources " + res + b" /Contents 8 0 R >>")
o5 = obj(5, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
o6 = obj(6, b"<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 /Length %d >>\nstream\n" % len(img) + img + b"\nendstream")
o7 = obj(7, b"<< /Length %d >>\nstream\n" % len(c0) + c0 + b"\nendstream")
o8 = obj(8, b"<< /Length %d >>\nstream\n" % len(c1) + c1 + b"\nendstream")
body = b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n"; offs=[]
for o in (o1,o2,o3,o4,o5,o6,o7,o8): offs.append(len(body)); body+=o
xref=len(body); n=len(offs)+1
body += b"xref\n0 %d\n0000000000 65535 f \n" % n
for off in offs: body += b"%010d 00000 n \n" % off
body += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (n, xref)
open(sys.argv[1],"wb").write(body)
PY
else
    echo "Skipping shared-stream-objstm.pdf (already exists)"
fi

if [[ ! -f "$FIX/objstm-lin-part9-head-anchor.pdf" ]]; then
    echo "Generating objstm-lin-part9-head-anchor.pdf ..."
    # Single-page PDF whose Part-9 `lc_other` set holds three objects with
    # deliberately ordered source numbers: an ObjStm-ineligible stream (obj 1),
    # a preserved object stream (obj 2), and the page tree (obj 8). qpdf writes
    # the page tree at the head of part 9 and then the remaining lc_other set in
    # object order (QPDF_linearization.cc:1279-1290), so the preserved container
    # must anchor after obj 1 rather than after the promoted page tree. The
    # catalog reaches objs 6/7 (the container members) and obj 1 through keys
    # that are not open-document keys, keeping all three in lc_other.
    python3 - "$FIX/objstm-lin-part9-head-anchor.pdf" <<'PY'
import struct
import sys
import zlib

out = bytearray()
offsets = {}


def add(num, body):
    offsets[num] = len(out)
    out.extend(b"%d 0 obj\n" % num)
    out.extend(body)
    out.extend(b"\nendobj\n")


def stream(dic, data):
    return b"<< " + dic + b" /Length %d >>\nstream\n" % len(data) + data + b"\nendstream"


out.extend(b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n")
add(1, stream(b"/Type /Foo", b"marker-one"))
m6 = b"<< /Type /Foo /Marker (six) >>"
m7 = b"<< /Type /Foo /Marker (seven) >>"
pairs = b"6 0 7 %d " % (len(m6) + 1)
add(2, stream(b"/Type /ObjStm /N 2 /First %d" % len(pairs), pairs + m6 + b" " + m7))
add(4, b"<< /Type /Catalog /Pages 8 0 R /A 6 0 R /B 7 0 R /C 1 0 R >>")
add(5, b"<< /Resources << >> /Type /Page /Parent 8 0 R /MediaBox [0 0 10 10] /Contents 9 0 R >>")
add(8, b"<< /Type /Pages /Kids [5 0 R] /Count 1 >>")
add(9, stream(b"", b"BT ET"))

xref_offset = len(out)
offsets[3] = xref_offset
size = 10
rows = bytearray()
for number in range(size):
    if number in (6, 7):
        rows += bytes([2]) + struct.pack(">I", 2) + bytes([number - 6])
    elif number in offsets:
        rows += bytes([1]) + struct.pack(">I", offsets[number]) + bytes([0])
    else:
        rows += bytes([0]) + struct.pack(">I", 0) + bytes([255])
compressed = zlib.compress(bytes(rows), 9)
out.extend(b"3 0 obj\n")
out.extend(
    b"<< /Type /XRef /Size %d /W [1 4 1] /Root 4 0 R /Filter /FlateDecode /Length %d >>\nstream\n"
    % (size, len(compressed))
)
out.extend(compressed)
out.extend(b"\nendstream\nendobj\n")
out.extend(b"startxref\n%d\n%%%%EOF\n" % xref_offset)
open(sys.argv[1], "wb").write(bytes(out))
PY
else
    echo "Skipping objstm-lin-part9-head-anchor.pdf (already exists)"
fi

if [[ ! -f "$FIX/objstm-lin-part9-head-tiebreak.pdf" ]]; then
    echo "Generating objstm-lin-part9-head-tiebreak.pdf ..."
    # Nested page tree whose intermediate /Pages node (obj 6) lives inside a
    # preserved object stream (obj 2) while the root /Pages node (obj 8) stays
    # plain. qpdf walks the page-tree user set as a std::set<QPDFObjGen> and
    # writes it at the head of part 9 (QPDF_linearization.cc:1281-1290), so the
    # container holding obj 6 precedes the root node. Collapsing the head group
    # to one rank loses that source order and swaps the two.
    python3 - "$FIX/objstm-lin-part9-head-tiebreak.pdf" <<'PY'
import struct
import sys
import zlib

out = bytearray()
offsets = {}


def add(num, body):
    offsets[num] = len(out)
    out.extend(b"%d 0 obj\n" % num)
    out.extend(body)
    out.extend(b"\nendobj\n")


def stream(dic, data):
    return b"<< " + dic + b" /Length %d >>\nstream\n" % len(data) + data + b"\nendstream"


out.extend(b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n")
add(1, stream(b"/Type /Foo", b"marker-one"))
m6 = b"<< /Type /Pages /Parent 8 0 R /Kids [5 0 R] /Count 1 >>"
m7 = b"<< /Type /Foo /Marker (seven) >>"
pairs = b"6 0 7 %d " % (len(m6) + 1)
add(2, stream(b"/Type /ObjStm /N 2 /First %d" % len(pairs), pairs + m6 + b" " + m7))
add(4, b"<< /Type /Catalog /Pages 8 0 R /B 7 0 R /C 1 0 R >>")
add(5, b"<< /Resources << >> /Type /Page /Parent 6 0 R /MediaBox [0 0 10 10] /Contents 9 0 R >>")
add(8, b"<< /Type /Pages /Kids [6 0 R] /Count 1 >>")
add(9, stream(b"", b"BT ET"))

xref_offset = len(out)
offsets[3] = xref_offset
size = 10
rows = bytearray()
for number in range(size):
    if number in (6, 7):
        rows += bytes([2]) + struct.pack(">I", 2) + bytes([number - 6])
    elif number in offsets:
        rows += bytes([1]) + struct.pack(">I", offsets[number]) + bytes([0])
    else:
        rows += bytes([0]) + struct.pack(">I", 0) + bytes([255])
compressed = zlib.compress(bytes(rows), 9)
out.extend(b"3 0 obj\n")
out.extend(
    b"<< /Type /XRef /Size %d /W [1 4 1] /Root 4 0 R /Filter /FlateDecode /Length %d >>\nstream\n"
    % (size, len(compressed))
)
out.extend(compressed)
out.extend(b"\nendstream\nendobj\n")
out.extend(b"startxref\n%d\n%%%%EOF\n" % xref_offset)
open(sys.argv[1], "wb").write(bytes(out))
PY
else
    echo "Skipping objstm-lin-part9-head-tiebreak.pdf (already exists)"
fi

if [[ ! -f "$FIX/objstm-lin-part9-head-container-order.pdf" ]]; then
    echo "Generating objstm-lin-part9-head-container-order.pdf ..."
    # Two-branch page tree whose head group straddles the preserved container:
    # plain /Pages nodes are obj 5 and obj 12, and the container (obj 7) holds
    # the third node (obj 6). qpdf's std::set walk emits 5, then the container,
    # then 12, so the container needs its own source number as the within-group
    # key rather than a single collapsed head rank.
    python3 - "$FIX/objstm-lin-part9-head-container-order.pdf" <<'PY'
import struct
import sys
import zlib

out = bytearray()
offsets = {}


def add(num, body):
    offsets[num] = len(out)
    out.extend(b"%d 0 obj\n" % num)
    out.extend(body)
    out.extend(b"\nendobj\n")


def stream(dic, data):
    return b"<< " + dic + b" /Length %d >>\nstream\n" % len(data) + data + b"\nendstream"


out.extend(b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n")
add(1, stream(b"/Type /Foo", b"marker-one"))
add(4, b"<< /Type /Catalog /Pages 12 0 R /B 8 0 R /C 1 0 R >>")
add(5, b"<< /Type /Pages /Parent 12 0 R /Kids [9 0 R] /Count 1 >>")
m6 = b"<< /Type /Pages /Parent 12 0 R /Kids [10 0 R] /Count 1 >>"
m8 = b"<< /Type /Foo /Marker (eight) >>"
pairs = b"6 0 8 %d " % (len(m6) + 1)
add(7, stream(b"/Type /ObjStm /N 2 /First %d" % len(pairs), pairs + m6 + b" " + m8))
add(9, b"<< /Resources << >> /Type /Page /Parent 5 0 R /MediaBox [0 0 10 10] /Contents 11 0 R >>")
add(10, b"<< /Resources << >> /Type /Page /Parent 6 0 R /MediaBox [0 0 10 10] /Contents 13 0 R >>")
add(11, stream(b"", b"BT ET"))
add(12, b"<< /Type /Pages /Kids [5 0 R 6 0 R] /Count 2 >>")
add(13, stream(b"", b"BT ET"))

xref_offset = len(out)
offsets[3] = xref_offset
size = 14
rows = bytearray()
for number in range(size):
    if number == 6:
        rows += bytes([2]) + struct.pack(">I", 7) + bytes([0])
    elif number == 8:
        rows += bytes([2]) + struct.pack(">I", 7) + bytes([1])
    elif number in offsets:
        rows += bytes([1]) + struct.pack(">I", offsets[number]) + bytes([0])
    else:
        rows += bytes([0]) + struct.pack(">I", 0) + bytes([255])
compressed = zlib.compress(bytes(rows), 9)
out.extend(b"3 0 obj\n")
out.extend(
    b"<< /Type /XRef /Size %d /W [1 4 1] /Root 4 0 R /Filter /FlateDecode /Length %d >>\nstream\n"
    % (size, len(compressed))
)
out.extend(compressed)
out.extend(b"\nendstream\nendobj\n")
out.extend(b"startxref\n%d\n%%%%EOF\n" % xref_offset)
open(sys.argv[1], "wb").write(bytes(out))
PY
else
    echo "Skipping objstm-lin-part9-head-container-order.pdf (already exists)"
fi

if [[ ! -f "$FIX/missing-trailer-info.pdf" ]]; then
    echo "Generating missing-trailer-info.pdf ..."
    # flpdf-4vpi: malformed single-page input whose trailer references a missing
    # indirect object (/Info 99 0 R, no xref entry, /Size deliberately 100).
    # compressible_objgens admits the Null-resolving ref into the linearized
    # ObjStm membership; the generate planner must drop it instead of panicking.
    # qpdf processes it with warnings, so its golden is generated with
    # --warning-exit-0 below.
    python3 - "$FIX/missing-trailer-info.pdf" <<'PY'
import sys
body = b"%PDF-1.4\n"; offs = []
for n, d in ((1, b"<< /Type /Catalog /Pages 2 0 R >>"),
             (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
             (3, b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>")):
    offs.append(len(body)); body += b"%d 0 obj\n" % n + d + b"\nendobj\n"
xref = len(body)
body += b"xref\n0 4\n0000000000 65535 f \n"
for off in offs: body += b"%010d 00000 n \n" % off
body += b"trailer\n<< /Size 100 /Root 1 0 R /Info 99 0 R >>\nstartxref\n%d\n%%%%EOF\n" % xref
open(sys.argv[1], "wb").write(body)
PY
else
    echo "Skipping missing-trailer-info.pdf (already exists)"
fi

if [[ ! -f "$FIX/null-visible-matrix.pdf" ]]; then
    echo "Generating null-visible matrix fixture ..."
    python3 - "$FIX/null-visible-matrix.pdf" <<'PY'
import sys

def write_classic(path, objects, size, free_numbers=()):
    body = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n"
    offsets = {}
    for number, object_body in objects:
        offsets[number] = len(body)
        body += b"%d 0 obj\n" % number + object_body + b"\nendobj\n"
    xref = len(body)
    body += b"xref\n0 %d\n" % (max(max(offsets), max(free_numbers, default=0)) + 1)
    body += b"0000000000 65535 f \n"
    for number in range(1, max(max(offsets), max(free_numbers, default=0)) + 1):
        if number in offsets:
            body += b"%010d 00000 n \n" % offsets[number]
        else:
            body += b"0000000000 00000 f \n"
    body += (
        b"trailer\n<< /Size %d /Root 1 0 R >>\n"
        b"startxref\n%d\n%%%%EOF\n"
    ) % (size, xref)
    open(path, "wb").write(body)

matrix_objects = [
    (1, b"<< /Type /Catalog /Pages 2 0 R /DirectNull null /Zero 0 0 R "
        b"/Missing 99 0 R /Free 8 0 R /RealNull 5 0 R /Holder 6 0 R "
        b"/Nested << /Drop 5 0 R /KeepArray [0 0 R 99 0 R 8 0 R 5 0 R 6 0 R] >> "
        b"/KeepArray [0 0 R 99 0 R 8 0 R 5 0 R 6 0 R] "
        b"/ArrayDict [<< /Drop 5 0 R /Keep 6 0 R >>] >>"),
    (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
    (3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
        b"/Resources << >> /Contents 4 0 R >>"),
    (4, b"<< /Length 0 /Drop 5 0 R >>\nstream\n\nendstream"),
    (5, b"null"),
    (6, b"5 0 R"),
]

write_classic(sys.argv[1], matrix_objects, size=100, free_numbers=(7, 8))
PY
else
    echo "Skipping null-visible matrix fixture (already exists)"
fi

if [[ ! -f "$FIX/null-visible-split-boundary.pdf" ]]; then
    echo "Generating null-visible split-boundary fixture ..."
    python3 - "$FIX/null-visible-split-boundary.pdf" <<'PY'
import sys

def write_classic(path, objects, size, free_numbers=()):
    body = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n"
    offsets = {}
    for number, object_body in objects:
        offsets[number] = len(body)
        body += b"%d 0 obj\n" % number + object_body + b"\nendobj\n"
    xref = len(body)
    body += b"xref\n0 %d\n" % (max(max(offsets), max(free_numbers, default=0)) + 1)
    body += b"0000000000 65535 f \n"
    for number in range(1, max(max(offsets), max(free_numbers, default=0)) + 1):
        if number in offsets:
            body += b"%010d 00000 n \n" % offsets[number]
        else:
            body += b"0000000000 00000 f \n"
    body += (
        b"trailer\n<< /Size %d /Root 1 0 R >>\n"
        b"startxref\n%d\n%%%%EOF\n"
    ) % (size, xref)
    open(path, "wb").write(body)

candidate_refs = b" ".join(b"%d 0 R" % number for number in range(5, 107))
boundary_objects = [
    (1, b"<< /Type /Catalog /Pages 2 0 R /ADrop 4 0 R /ZCandidates ["
        + candidate_refs + b" 4 0 R] >>"),
    (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
    (3, b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>"),
    (4, b"null"),
]
boundary_objects.extend(
    (number, b"<< /Candidate %d >>" % number)
    for number in range(5, 107)
)
write_classic(sys.argv[1], boundary_objects, size=107)
PY
else
    echo "Skipping null-visible split-boundary fixture (already exists)"
fi

if [[ ! -f "$FIX/null-visible-stale-generation.pdf" ]]; then
    echo "Generating null-visible stale-generation fixture ..."
    python3 - "$FIX/null-visible-stale-generation.pdf" <<'PY'
import sys

body = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n"
offsets = {}
objects = [
    (1, 0, b"<< /Type /Catalog /Pages 2 0 R /Candidates [4 0 R 4 1 R] >>"),
    (2, 0, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
    (3, 0, b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>"),
    (4, 1, b"<< /Current true >>"),
]
for number, generation, object_body in objects:
    offsets[number] = (len(body), generation)
    body += b"%d %d obj\n" % (number, generation) + object_body + b"\nendobj\n"
xref = len(body)
body += b"xref\n0 5\n0000000000 65535 f \n"
for number in range(1, 5):
    offset, generation = offsets[number]
    body += b"%010d %05d n \n" % (offset, generation)
body += (
    b"trailer\n<< /Size 5 /Root 1 0 R >>\n"
    b"startxref\n%d\n%%%%EOF\n"
) % xref
open(sys.argv[1], "wb").write(body)
PY
else
    echo "Skipping null-visible stale-generation fixture (already exists)"
fi

if [[ ! -f "$FIX/null-visible-cycle.pdf" ]]; then
    echo "Generating null-visible-cycle.pdf ..."
    python3 - "$FIX/null-visible-cycle.pdf" <<'PY'
import sys

def write_classic(path, objects, size, free_numbers=()):
    body = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n"
    offsets = {}
    for number, object_body in objects:
        offsets[number] = len(body)
        body += b"%d 0 obj\n" % number + object_body + b"\nendobj\n"
    xref = len(body)
    body += b"xref\n0 %d\n" % (max(max(offsets), max(free_numbers, default=0)) + 1)
    body += b"0000000000 65535 f \n"
    for number in range(1, max(max(offsets), max(free_numbers, default=0)) + 1):
        if number in offsets:
            body += b"%010d 00000 n \n" % offsets[number]
        else:
            body += b"0000000000 00000 f \n"
    body += (
        b"trailer\n<< /Size %d /Root 1 0 R >>\n"
        b"startxref\n%d\n%%%%EOF\n"
    ) % (size, xref)
    open(path, "wb").write(body)

cycle_objects = [
    (1, b"<< /Type /Catalog /Pages 2 0 R /Cycle 6 0 R >>"),
    (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
    (3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
        b"/Resources << >> /Contents 4 0 R >>"),
    (4, b"<< /Length 0 >>\nstream\n\nendstream"),
    (5, b"null"),
    (6, b"7 0 R"),
    (7, b"6 0 R"),
]

write_classic(sys.argv[1], cycle_objects, size=8)
PY
else
    echo "Skipping null-visible-cycle.pdf (already exists)"
fi

if [[ ! -f "$FIX/null-visible-matrix-objstm.pdf" ]]; then
    echo "Generating null-visible-matrix-objstm.pdf ..."
    python3 - "$FIX/null-visible-matrix-objstm.pdf" <<'PY'
import sys
import zlib

matrix_objects = [
    (1, b"<< /Type /Catalog /Pages 2 0 R /DirectNull null /Zero 0 0 R "
        b"/Missing 99 0 R /Free 8 0 R /RealNull 5 0 R /Holder 6 0 R "
        b"/Nested << /Drop 5 0 R /KeepArray [0 0 R 99 0 R 8 0 R 5 0 R 6 0 R] >> "
        b"/KeepArray [0 0 R 99 0 R 8 0 R 5 0 R 6 0 R] "
        b"/ArrayDict [<< /Drop 5 0 R /Keep 6 0 R >>] >>"),
    (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
    (3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
        b"/Resources << >> /Contents 4 0 R >>"),
    (4, b"<< /Length 0 /Drop 5 0 R >>\nstream\n\nendstream"),
    (5, b"null"),
    (6, b"5 0 R"),
]

members = [matrix_objects[i] for i in (0, 1, 2, 4, 5)]
pair_table = b""
member_body = b""
for index, (number, object_body) in enumerate(members):
    pair_table += b"%d %d " % (number, len(member_body))
    member_body += object_body
    if index + 1 < len(members):
        member_body += b"\n"
objstm_data = zlib.compress(pair_table + member_body)

body = b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n"
offset4 = len(body)
body += b"4 0 obj\n" + matrix_objects[3][1] + b"\nendobj\n"
offset9 = len(body)
body += (
    b"9 0 obj\n<< /Type /ObjStm /N 5 /First %d /Length %d "
    b"/Filter /FlateDecode >>\nstream\n" % (len(pair_table), len(objstm_data))
)
body += objstm_data + b"\nendstream\nendobj\n"
offset10 = len(body)

def append_xref_entry(entries, entry_type, field1, field2):
    entries.append(entry_type)
    entries.extend(field1.to_bytes(4, "big"))
    entries.extend(field2.to_bytes(2, "big"))

xref_entries = bytearray()
append_xref_entry(xref_entries, 0, 0, 65535)
append_xref_entry(xref_entries, 2, 9, 0)
append_xref_entry(xref_entries, 2, 9, 1)
append_xref_entry(xref_entries, 2, 9, 2)
append_xref_entry(xref_entries, 1, offset4, 0)
append_xref_entry(xref_entries, 2, 9, 3)
append_xref_entry(xref_entries, 2, 9, 4)
append_xref_entry(xref_entries, 0, 0, 0)
append_xref_entry(xref_entries, 0, 0, 0)
append_xref_entry(xref_entries, 1, offset9, 0)
append_xref_entry(xref_entries, 1, offset10, 0)
xref_data = zlib.compress(bytes(xref_entries))

body += (
    b"10 0 obj\n<< /Type /XRef /W [1 4 2] /Index [0 11] /Size 100 "
    b"/Root 1 0 R /Length %d /Filter /FlateDecode >>\nstream\n" % len(xref_data)
)
body += xref_data + b"\nendstream\nendobj\n"
body += b"startxref\n%d\n%%%%EOF\n" % offset10
open(sys.argv[1], "wb").write(body)
PY
else
    echo "Skipping null-visible-matrix-objstm.pdf (already exists)"
fi

if [[ ! -f "$FIX/null-visible-stale-generation-objstm.pdf" ]]; then
    echo "Generating null-visible stale-generation ObjStm fixture ..."
    python3 - "$FIX/null-visible-stale-generation-objstm.pdf" <<'PY'
import sys
import zlib

members = [
    (1, b"<< /Type /Catalog /Pages 2 0 R /Candidates [4 0 R 4 1 R] >>"),
    (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
    (3, b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>"),
]
pair_table = b""
member_body = b""
for index, (number, object_body) in enumerate(members):
    pair_table += b"%d %d " % (number, len(member_body))
    member_body += object_body
    if index + 1 < len(members):
        member_body += b"\n"
objstm_data = zlib.compress(pair_table + member_body)

body = b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n"
offset4 = len(body)
body += b"4 1 obj\n<< /Current true >>\nendobj\n"
offset9 = len(body)
body += (
    b"9 0 obj\n<< /Type /ObjStm /N 3 /First %d /Length %d "
    b"/Filter /FlateDecode >>\nstream\n" % (len(pair_table), len(objstm_data))
)
body += objstm_data + b"\nendstream\nendobj\n"
offset10 = len(body)

def append_xref_entry(entries, entry_type, field1, field2):
    entries.append(entry_type)
    entries.extend(field1.to_bytes(4, "big"))
    entries.extend(field2.to_bytes(2, "big"))

xref_entries = bytearray()
append_xref_entry(xref_entries, 0, 0, 65535)
append_xref_entry(xref_entries, 2, 9, 0)
append_xref_entry(xref_entries, 2, 9, 1)
append_xref_entry(xref_entries, 2, 9, 2)
append_xref_entry(xref_entries, 1, offset4, 1)
for _number in range(5, 9):
    append_xref_entry(xref_entries, 0, 0, 0)
append_xref_entry(xref_entries, 1, offset9, 0)
append_xref_entry(xref_entries, 1, offset10, 0)
xref_data = zlib.compress(bytes(xref_entries))

body += (
    b"10 0 obj\n<< /Type /XRef /W [1 4 2] /Index [0 11] /Size 11 "
    b"/Root 1 0 R /Length %d /Filter /FlateDecode >>\nstream\n" % len(xref_data)
)
body += xref_data + b"\nendstream\nendobj\n"
body += b"startxref\n%d\n%%%%EOF\n" % offset10
open(sys.argv[1], "wb").write(body)
PY
else
    echo "Skipping null-visible stale-generation ObjStm fixture (already exists)"
fi

if [[ ! -f "$FIX/null-visible-preserve-mixed.pdf" || \
      ! -f "$FIX/null-visible-preserve-unreachable.pdf" || \
      ! -f "$FIX/null-visible-preserve-empty-removed.pdf" || \
      ! -f "$FIX/null-visible-preserve-over-100.pdf" || \
      ! -f "$FIX/null-visible-preserve-signature.pdf" || \
      ! -f "$FIX/null-visible-preserve-signature-null-fields.pdf" ]]; then
    echo "Generating Preserve reachability/container-boundary fixtures ..."
    python3 - \
        "$FIX/null-visible-preserve-mixed.pdf" \
        "$FIX/null-visible-preserve-unreachable.pdf" \
        "$FIX/null-visible-preserve-over-100.pdf" \
        "$FIX/null-visible-preserve-signature.pdf" \
        "$FIX/null-visible-preserve-signature-null-fields.pdf" \
        "$FIX/null-visible-preserve-empty-removed.pdf" <<'PY'
import sys
import zlib

def write_objstm(path, plain_objects, members, container_number, xref_number):
    pair_table = b""
    member_body = b""
    for index, (number, object_body) in enumerate(members):
        pair_table += b"%d %d " % (number, len(member_body))
        member_body += object_body
        if index + 1 < len(members):
            member_body += b"\n"
    objstm_data = zlib.compress(pair_table + member_body)

    body = b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n"
    offsets = {}
    for number, object_body in plain_objects:
        offsets[number] = len(body)
        body += b"%d 0 obj\n" % number + object_body + b"\nendobj\n"
    offsets[container_number] = len(body)
    body += (
        b"%d 0 obj\n<< /Type /ObjStm /N %d /First %d /Length %d "
        b"/Filter /FlateDecode >>\nstream\n"
        % (container_number, len(members), len(pair_table), len(objstm_data))
    )
    body += objstm_data + b"\nendstream\nendobj\n"
    offsets[xref_number] = len(body)

    member_indices = {
        number: index for index, (number, _object_body) in enumerate(members)
    }

    def append_xref_entry(entries, entry_type, field1, field2):
        entries.append(entry_type)
        entries.extend(field1.to_bytes(4, "big"))
        entries.extend(field2.to_bytes(2, "big"))

    size = xref_number + 1
    xref_entries = bytearray()
    for number in range(size):
        if number == 0:
            append_xref_entry(xref_entries, 0, 0, 65535)
        elif number in member_indices:
            append_xref_entry(
                xref_entries, 2, container_number, member_indices[number]
            )
        elif number in offsets:
            append_xref_entry(xref_entries, 1, offsets[number], 0)
        else:
            append_xref_entry(xref_entries, 0, 0, 0)
    xref_data = zlib.compress(bytes(xref_entries))

    body += (
        b"%d 0 obj\n<< /Type /XRef /W [1 4 2] /Index [0 %d] /Size %d "
        b"/Root 1 0 R /Length %d /Filter /FlateDecode >>\nstream\n"
        % (xref_number, size, size, len(xref_data))
    )
    body += xref_data + b"\nendstream\nendobj\n"
    body += b"startxref\n%d\n%%%%EOF\n" % offsets[xref_number]
    open(path, "wb").write(body)

empty_stream = b"<< /Length 0 >>\nstream\n\nendstream"

write_objstm(
    sys.argv[1],
    [(4, empty_stream)],
    [
        (1, b"<< /Type /Catalog /Pages 2 0 R /Reachable 5 0 R >>"),
        (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        (3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
            b"/Resources << >> /Contents 4 0 R >>"),
        (5, b"<< /Label (reachable) >>"),
        (6, b"<< /Label (unreachable sibling) >>"),
    ],
    container_number=9,
    xref_number=10,
)

write_objstm(
    sys.argv[2],
    [
        (1, b"<< /Type /Catalog /Pages 2 0 R >>"),
        (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        (3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
            b"/Resources << >> /Contents 4 0 R >>"),
        (4, empty_stream),
    ],
    [
        (5, b"<< /Next 6 0 R /Label (unreachable root) >>"),
        (6, b"<< /Label (unreachable child) >>"),
    ],
    container_number=9,
    xref_number=10,
)

many_refs = b" ".join(b"%d 0 R" % number for number in range(5, 106))
many_members = [
    (1, b"<< /Type /Catalog /Pages 2 0 R /Many [" + many_refs + b"] >>"),
    (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
    (3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
        b"/Resources << >> /Contents 4 0 R >>"),
]
many_members.extend(
    (number, b"<< /Ordinal %d >>" % number) for number in range(5, 106)
)
write_objstm(
    sys.argv[3],
    [(4, empty_stream)],
    many_members,
    container_number=106,
    xref_number=107,
)

write_objstm(
    sys.argv[4],
    [(4, empty_stream)],
    [
        (1, b"<< /Type /Catalog /Pages 2 0 R /Signature 5 0 R >>"),
        (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        (3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
            b"/Resources << >> /Contents 4 0 R >>"),
        (5, b"<< /Type /Sig /ByteRange [0 10 20 30] /Contents <00> >>"),
    ],
    container_number=9,
    xref_number=10,
)

write_objstm(
    sys.argv[5],
    [(4, empty_stream)],
    [
        (1, b"<< /Type /Catalog /Pages 2 0 R /Signatures [5 0 R 6 0 R] >>"),
        (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        (3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
            b"/Resources << >> /Contents 4 0 R >>"),
        (5, b"<< /Type /Sig /ByteRange null /Contents <00> >>"),
        (6, b"<< /Type /Sig /ByteRange 7 0 R /Contents <00> >>"),
        (7, b"null"),
    ],
    container_number=9,
    xref_number=10,
)

# The source ObjStm is fully unreachable, so Preserve retains zero containers.
# During the same getCompressibleObjGens walk qpdf sees 4 0 R before the current
# 4 1 R, removes the stale generation, and serializes that array slot as direct
# null. Object 7's xref entry is free at generation 2 while the array names
# 7 1 R; it controls that a higher FREE generation does not enter removed_refs
# (the free reference keeps qpdf's ordinary indirect-null resurrection path).
def write_empty_preserve_removed(path):
    def append_entry(entries, entry_type, field1, field2):
        entries.append(entry_type)
        entries.extend(field1.to_bytes(4, "big"))
        entries.extend(field2.to_bytes(2, "big"))

    plain_objects = [
        (
            1,
            0,
            b"<< /Type /Catalog /Pages 2 0 R "
            b"/Candidates [4 0 R 4 1 R 7 1 R] >>",
        ),
        (2, 0, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        (
            3,
            0,
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
        ),
        (4, 1, b"<< /Current true >>"),
    ]
    members = [
        (5, b"<< /Next 6 0 R /Label (unreachable root) >>"),
        (6, b"<< /Label (unreachable child) >>"),
    ]
    pair_table = b""
    member_body = b""
    for index, (number, object_body) in enumerate(members):
        pair_table += b"%d %d " % (number, len(member_body))
        member_body += object_body
        if index + 1 < len(members):
            member_body += b"\n"
    objstm_data = zlib.compress(pair_table + member_body)

    body = b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n"
    offsets = {}
    generations = {}
    for number, generation, object_body in plain_objects:
        offsets[number] = len(body)
        generations[number] = generation
        body += (
            b"%d %d obj\n" % (number, generation)
            + object_body
            + b"\nendobj\n"
        )
    offsets[9] = len(body)
    body += (
        b"9 0 obj\n<< /Type /ObjStm /N 2 /First %d /Length %d "
        b"/Filter /FlateDecode >>\nstream\n"
        % (len(pair_table), len(objstm_data))
    )
    body += objstm_data + b"\nendstream\nendobj\n"
    offsets[10] = len(body)

    member_indices = {number: index for index, (number, _body) in enumerate(members)}
    xref_entries = bytearray()
    for number in range(11):
        if number == 0:
            append_entry(xref_entries, 0, 0, 65535)
        elif number in member_indices:
            append_entry(xref_entries, 2, 9, member_indices[number])
        elif number == 7:
            append_entry(xref_entries, 0, 0, 2)
        elif number in offsets:
            append_entry(
                xref_entries, 1, offsets[number], generations.get(number, 0)
            )
        else:
            append_entry(xref_entries, 0, 0, 0)
    xref_data = zlib.compress(bytes(xref_entries))
    body += (
        b"10 0 obj\n<< /Type /XRef /W [1 4 2] /Index [0 11] /Size 11 "
        b"/Root 1 0 R /Length %d /Filter /FlateDecode >>\nstream\n"
        % len(xref_data)
    )
    body += xref_data + b"\nendstream\nendobj\n"
    body += b"startxref\n%d\n%%%%EOF\n" % offsets[10]
    open(path, "wb").write(body)


write_empty_preserve_removed(sys.argv[6])
PY
else
    echo "Skipping Preserve reachability/container-boundary fixtures (already exist)"
fi

if [[ ! -f "$FIX/objstm-lin-split-boundary.pdf" ]]; then
    echo "Generating objstm-lin-split-boundary.pdf ..."
    # flpdf-4vpi / PR #421 Codex review: a real /Info (obj 4) plus 100 missing
    # /Junk trailer refs. The missing refs push the compressible set across the
    # 100-member even-split boundary, so an after-split filter would scatter the
    # two real members (/Info + /Pages) into two ObjStms; qpdf drops the missing
    # refs first and emits one /N 2 ObjStm. Malformed => qpdf warns (--warning-exit-0).
    python3 - "$FIX/objstm-lin-split-boundary.pdf" <<'PY'
import sys
junk = "".join("/J%d %d 0 R " % (i, 10 + i) for i in range(100))
body = b"%PDF-1.4\n"; offs = {}
for n, d in ((1, b"<< /Type /Catalog /Pages 2 0 R >>"),
             (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
             (3, b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>"),
             (4, b"<< /Producer (flpdf-test) >>")):
    offs[n] = len(body); body += b"%d 0 obj\n" % n + d + b"\nendobj\n"
xref = len(body)
body += b"xref\n0 5\n0000000000 65535 f \n"
for n in (1, 2, 3, 4): body += b"%010d 00000 n \n" % offs[n]
body += ("trailer\n<< /Size 110 /Root 1 0 R /Info 4 0 R %s>>\nstartxref\n%d\n%%%%EOF\n" % (junk, xref)).encode()
open(sys.argv[1], "wb").write(body)
PY
else
    echo "Skipping objstm-lin-split-boundary.pdf (already exists)"
fi

if [[ ! -f "$FIX/dangling-body-one-page.pdf" ]]; then
    echo "Generating dangling-body-one-page.pdf ..."
    # flpdf-5apf: one-page.pdf re-serialised with null-resolving indirect refs
    # injected into a LIVE body object on BOTH halves so both code paths are
    # byte-pinned: the first page (obj 3, exercises the compute_closure skip —
    # /N, page-offset hints, /E /O /T) AND the Catalog (obj 4, exercises the
    # renumber_object emission drop). object-0 (0 0 R) and missing-xref (99 0 R,
    # /Size 8) refs: qpdf drops the null-valued dict keys and inlines `null` for
    # the object-0 array element. /ArrZero references ONLY object 0 (no live
    # first-page object) to avoid the orthogonal shared-object reorder (flpdf-8891).
    python3 - "$FIX/one-page.pdf" "$FIX/dangling-body-one-page.pdf" <<'PY'
import sys, re
src = open(sys.argv[1], "rb").read()
hdrs = {n: re.search(rb"\n%d 0 obj\n" % n, src).start() + 1 for n in range(1, 8)}
bodies = {}
for n in range(1, 8):
    end = src.index(b"\nendobj\n", hdrs[n])
    bodies[n] = src[hdrs[n]:end]
bodies[3] = (b"3 0 obj\n<<\n/Contents 7 0 R /MediaBox [ 0 0 612 792 ] /Parent 6 0 R "
             b"/Resources <<\n/Font 1 0 R /ProcSet [ /PDF /Text /ImageB /ImageC /ImageI ]\n>> "
             b"/Rotate 0 /Bad 0 0 R /Junk 99 0 R\n  /Type /Page\n>>")
bodies[4] = (b"4 0 obj\n<<\n/PageMode /UseNone /Pages 6 0 R /Type /Catalog "
             b"/Bad 0 0 R /Junk 99 0 R /Nested << /Inner 99 0 R >> /ArrZero [ 0 0 R ]\n>>")
out = bytearray(b"%PDF-1.3\n%\xe2\xe3\xcf\xd3\n")
offs = {}
for n in range(1, 8):
    offs[n] = len(out)
    out += bodies[n] + b"\nendobj\n"
xo = len(out)
out += b"xref\n0 8\n0000000000 65535 f \n"
for n in range(1, 8):
    out += b"%010d 00000 n \n" % offs[n]
out += b"trailer\n<< /Root 4 0 R /Info 5 0 R /Size 8 >>\nstartxref\n%d\n%%%%EOF\n" % xo
open(sys.argv[2], "wb").write(out)
PY
else
    echo "Skipping dangling-body-one-page.pdf (already exists)"
fi

if [[ ! -f "$FIX/catalog-firstpage-shared-one-page.pdf" ]]; then
    echo "Generating catalog-firstpage-shared-one-page.pdf ..."
    # flpdf-8891: one-page.pdf with a document-level (Catalog) reference to a
    # first-page object. The Catalog (obj 4) gains /Ref2 2 0 R pointing at the
    # page's Font (obj 2), which is also reachable from the first page via its
    # /Resources. qpdf categorizes obj 2 as lc_first_page_shared (in_first_page
    # AND others>0 from ou_root_key("/Ref2")), so part6 orders it AFTER the
    # first-page-private Content stream (Page, Resources, Content, Font). Any
    # non-open-document / non-/Outlines Catalog key (/Names, /Dests, ...) behaves
    # identically; /Ref2 is the minimal isolating edge. NOT dangling (orthogonal
    # to flpdf-5apf): obj 2 is a live first-page object.
    python3 - "$FIX/one-page.pdf" "$FIX/catalog-firstpage-shared-one-page.pdf" <<'PY'
import sys, re
src = open(sys.argv[1], "rb").read()
hdrs = {n: re.search(rb"\n%d 0 obj\n" % n, src).start() + 1 for n in range(1, 8)}
bodies = {}
for n in range(1, 8):
    end = src.index(b"\nendobj\n", hdrs[n])
    bodies[n] = src[hdrs[n]:end]
# Catalog is obj 4: add /Ref2 2 0 R (a document-level reference to first-page Font obj 2).
bodies[4] = (b"4 0 obj\n<<\n/PageMode /UseNone /Pages 6 0 R /Type /Catalog /Ref2 2 0 R\n>>")
out = bytearray(b"%PDF-1.3\n%\xe2\xe3\xcf\xd3\n")
offs = {}
for n in range(1, 8):
    offs[n] = len(out)
    out += bodies[n] + b"\nendobj\n"
xo = len(out)
out += b"xref\n0 8\n0000000000 65535 f \n"
for n in range(1, 8):
    out += b"%010d 00000 n \n" % offs[n]
out += b"trailer\n<< /Root 4 0 R /Info 5 0 R /Size 8 >>\nstartxref\n%d\n%%%%EOF\n" % xo
open(sys.argv[2], "wb").write(out)
PY
else
    echo "Skipping catalog-firstpage-shared-one-page.pdf (already exists)"
fi

if [[ ! -f "$FIX/catalog-firstpage-shared-two-page.pdf" ]]; then
    echo "Generating catalog-firstpage-shared-two-page.pdf ..."
    # flpdf-8891 (non-degenerate shape): two pages that SHARE a font (obj 6 ->
    # lc_first_page_shared via other_pages) while page 1 ALSO has a private font
    # (obj 7) referenced by the Catalog /Ref2 (lc_first_page_shared via others).
    # Both sharing signals coexist in part6's shared group; qpdf orders the
    # first-page section Page, Content(private), Font6, Font7 (shared, by source
    # number). Pins the classic byte layout on a multi-page document.
    python3 - "$FIX/catalog-firstpage-shared-two-page.pdf" <<'PY'
import sys
objs = {
    1: b"<< /Type /Catalog /Pages 2 0 R /Ref2 7 0 R >>",
    2: b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
    3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 6 0 R /F2 7 0 R >> >> /Contents 8 0 R >>",
    4: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 6 0 R >> >> /Contents 9 0 R >>",
    6: b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Name /F1 >>",
    7: b"<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Name /F2 >>",
}
c1 = b"BT /F1 12 Tf 72 720 Td (P1) Tj /F2 12 Tf (x) Tj ET"
c2 = b"BT /F1 12 Tf 72 720 Td (P2) Tj ET"
objs[8] = b"<< /Length %d >>\nstream\n%s\nendstream" % (len(c1), c1)
objs[9] = b"<< /Length %d >>\nstream\n%s\nendstream" % (len(c2), c2)
order = [1, 2, 3, 4, 6, 7, 8, 9]
out = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
offs = {}
for n in order:
    offs[n] = len(out)
    out += b"%d 0 obj\n" % n + objs[n] + b"\nendobj\n"
xo = len(out)
size = 10
out += b"xref\n0 %d\n" % size + b"0000000000 65535 f \n"
for n in range(1, size):
    out += (b"%010d 00000 n \n" % offs[n]) if n in offs else b"0000000000 65535 f \n"
out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (size, xo)
open(sys.argv[1], "wb").write(out)
PY
else
    echo "Skipping catalog-firstpage-shared-two-page.pdf (already exists)"
fi

if [[ ! -f "$FIX/catalog-otherpage-other-two-page.pdf" ]]; then
    echo "Generating catalog-otherpage-other-two-page.pdf ..."
    # flpdf-zda0: a non-first-page object (page-2 font, obj 7) that is BOTH
    # page-2-private (other_pages==1) AND referenced by a Catalog non-open-document
    # key (/Ref2 -> obj 7, others>0). qpdf categorizes it lc_other (part9), NOT
    # lc_other_page_private (part7), because part7 requires others==0
    # (QPDF_linearization.cc:1128). No /Info in the trailer keeps part9 unambiguous
    # (only the pages tree + obj 7 are lc_other). Page 1 keeps its own private font
    # (obj 6, first-page-private) for a non-degenerate first-page section.
    python3 - "$FIX/catalog-otherpage-other-two-page.pdf" <<'PY'
import sys
objs = {
    1: b"<< /Type /Catalog /Pages 2 0 R /Ref2 7 0 R >>",
    2: b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
    3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 6 0 R >> >> /Contents 8 0 R >>",
    4: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F2 7 0 R >> >> /Contents 9 0 R >>",
    6: b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Name /F1 >>",
    7: b"<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Name /F2 >>",
}
c1 = b"BT /F1 12 Tf 72 720 Td (P1) Tj ET"
c2 = b"BT /F2 12 Tf 72 720 Td (P2) Tj ET"
objs[8] = b"<< /Length %d >>\nstream\n%s\nendstream" % (len(c1), c1)
objs[9] = b"<< /Length %d >>\nstream\n%s\nendstream" % (len(c2), c2)
order = [1, 2, 3, 4, 6, 7, 8, 9]
out = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
offs = {}
for n in order:
    offs[n] = len(out)
    out += b"%d 0 obj\n" % n + objs[n] + b"\nendobj\n"
xo = len(out)
size = 10
out += b"xref\n0 %d\n" % size + b"0000000000 65535 f \n"
for n in range(1, size):
    out += (b"%010d 00000 n \n" % offs[n]) if n in offs else b"0000000000 65535 f \n"
out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (size, xo)
open(sys.argv[1], "wb").write(out)
PY
else
    echo "Skipping catalog-otherpage-other-two-page.pdf (already exists)"
fi

if [[ ! -f "$FIX/catalog-otherpage-other-info-two-page.pdf" ]]; then
    echo "Generating catalog-otherpage-other-info-two-page.pdf ..."
    # flpdf-jggp: the catalog-otherpage-other-two-page shape (page-2 font obj 7 is
    # lc_other/part9 via /Ref2, flpdf-zda0) PLUS a real /Info dict (obj 10). qpdf
    # treats /Info as an ordinary member of the number-sorted part9 remaining
    # lc_other set (QPDF_linearization.cc:1335, std::set<QPDFObjGen>), so the font
    # (obj 7 < 10) precedes /Info: qpdf gives the font new number 4 and /Info 5.
    # flpdf used to promote /Info to a fixed part9-head slot (before the font),
    # diverging at the trailer /Info N 0 R. CLASSIC ONLY (generate sibling tracked
    # separately). obj 5 stays free (mirrors the base fixture's numbering gap).
    python3 - "$FIX/catalog-otherpage-other-info-two-page.pdf" <<'PY'
import sys
objs = {
    1: b"<< /Type /Catalog /Pages 2 0 R /Ref2 7 0 R >>",
    2: b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
    3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 6 0 R >> >> /Contents 8 0 R >>",
    4: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F2 7 0 R >> >> /Contents 9 0 R >>",
    6: b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Name /F1 >>",
    7: b"<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Name /F2 >>",
    10: b"<< /Producer (flpdf-test) >>",
}
c1 = b"BT /F1 12 Tf 72 720 Td (P1) Tj ET"
c2 = b"BT /F2 12 Tf 72 720 Td (P2) Tj ET"
objs[8] = b"<< /Length %d >>\nstream\n%s\nendstream" % (len(c1), c1)
objs[9] = b"<< /Length %d >>\nstream\n%s\nendstream" % (len(c2), c2)
order = [1, 2, 3, 4, 6, 7, 8, 9, 10]
out = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
offs = {}
for n in order:
    offs[n] = len(out)
    out += b"%d 0 obj\n" % n + objs[n] + b"\nendobj\n"
xo = len(out)
size = 11
out += b"xref\n0 %d\n" % size + b"0000000000 65535 f \n"
for n in range(1, size):
    out += (b"%010d 00000 n \n" % offs[n]) if n in offs else b"0000000000 65535 f \n"
out += b"trailer\n<< /Size %d /Root 1 0 R /Info 10 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (size, xo)
open(sys.argv[1], "wb").write(out)
PY
else
    echo "Skipping catalog-otherpage-other-info-two-page.pdf (already exists)"
fi

if [[ ! -f "$FIX/pages-ext-firstpage-shared-one-page.pdf" ]]; then
    echo "Generating pages-ext-firstpage-shared-one-page.pdf ..."
    # flpdf-8891 (page-tree custom key): the interior /Pages node carries a custom
    # extension key /Ext -> the first-page Font (obj 2), which the page also
    # reaches via /Resources. qpdf keeps non-inheritable custom keys on /Pages
    # nodes through pushInheritedAttributesToPage, so ou_root_key("/Pages")
    # reaches the Font => lc_first_page_shared. The Font has a LOWER source number
    # (2) than the Content (5), so the private-before-shared rule is what orders
    # the section (Page, Content, Font); a source-number-only sort would emit Font
    # first and diverge.
    python3 - "$FIX/pages-ext-firstpage-shared-one-page.pdf" <<'PY'
import sys
objs = {
    1: b"<< /Type /Catalog /Pages 4 0 R >>",
    2: b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Name /F1 >>",
    4: b"<< /Type /Pages /Kids [3 0 R] /Count 1 /Ext 2 0 R >>",
    3: b"<< /Type /Page /Parent 4 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 2 0 R >> >> /Contents 5 0 R >>",
}
c = b"BT /F1 12 Tf 72 720 Td (P1) Tj ET"
objs[5] = b"<< /Length %d >>\nstream\n%s\nendstream" % (len(c), c)
order = [1, 2, 3, 4, 5]
out = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
offs = {}
for n in order:
    offs[n] = len(out)
    out += b"%d 0 obj\n" % n + objs[n] + b"\nendobj\n"
xo = len(out)
size = 6
out += b"xref\n0 %d\n" % size + b"0000000000 65535 f \n"
for n in range(1, size):
    out += (b"%010d 00000 n \n" % offs[n]) if n in offs else b"0000000000 65535 f \n"
out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (size, xo)
open(sys.argv[1], "wb").write(out)
PY
else
    echo "Skipping pages-ext-firstpage-shared-one-page.pdf (already exists)"
fi

if [[ ! -f "$FIX/inherited-resources-one-page.pdf" ]]; then
    echo "Generating inherited-resources-one-page.pdf ..."
    # flpdf-8wo1: a realistic single-page document exercising inherited-attribute
    # push during linearization. The /Pages node (obj 2) holds a DIRECT
    # /Resources dict (not a reference), so pushing it down to the /Page leaf
    # (obj 3, which has no local /Resources) mints a fresh indirect object for
    # the copy while stripping the source dict from the now-interior /Pages
    # node. The content stream (obj 4) genuinely uses the inherited font /F1
    # (obj 5), so the fixture is a real rendering case, not a structure-only
    # probe.
    python3 - "$FIX/inherited-resources-one-page.pdf" <<'PY'
import sys
objs = {
    1: b"<< /Type /Catalog /Pages 2 0 R >>",
    2: b"<< /Type /Pages /Kids [3 0 R] /Count 1 /Resources << /Font << /F1 5 0 R >> >> >>",
    3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R >>",
    5: b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
}
c = b"BT /F1 24 Tf 100 700 Td (Hello) Tj ET"
objs[4] = b"<< /Length %d >>\nstream\n%s\nendstream" % (len(c), c)
order = [1, 2, 3, 4, 5]
out = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
offs = {}
for n in order:
    offs[n] = len(out)
    out += b"%d 0 obj\n" % n + objs[n] + b"\nendobj\n"
xo = len(out)
size = 6
out += b"xref\n0 %d\n" % size + b"0000000000 65535 f \n"
for n in range(1, size):
    out += (b"%010d 00000 n \n" % offs[n]) if n in offs else b"0000000000 65535 f \n"
out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (size, xo)
open(sys.argv[1], "wb").write(out)
PY
else
    echo "Skipping inherited-resources-one-page.pdf (already exists)"
fi

if [[ ! -f "$FIX/inherited-rotate-one-page.pdf" ]]; then
    echo "Generating inherited-rotate-one-page.pdf ..."
    # flpdf-d8pc: the pure-SCALAR sibling of inherited-resources-one-page. The
    # /Pages node (obj 2) holds a DIRECT scalar /Rotate 90 and the /Page leaf
    # (obj 3) carries no /Rotate. During linearization qpdf's
    # pushInheritedAttributesToPage copies the scalar down to the leaf BY VALUE
    # (a literal /Rotate 90, no new indirect object minted) and strips it from
    # the now-interior /Pages node — distinct from the /Resources case, whose
    # non-scalar dict mints a fresh object. The leaf keeps its OWN /Resources so
    # the fixture isolates /Rotate inheritance, and its content stream (obj 4)
    # genuinely uses the font /F1 (obj 5), making it a real rendering case.
    python3 - "$FIX/inherited-rotate-one-page.pdf" <<'PY'
import sys
objs = {
    1: b"<< /Type /Catalog /Pages 2 0 R >>",
    2: b"<< /Type /Pages /Kids [3 0 R] /Count 1 /Rotate 90 >>",
    3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792]"
       b" /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>",
    5: b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
}
c = b"BT /F1 24 Tf 100 700 Td (Hello) Tj ET"
objs[4] = b"<< /Length %d >>\nstream\n%s\nendstream" % (len(c), c)
order = [1, 2, 3, 4, 5]
out = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
offs = {}
for n in order:
    offs[n] = len(out)
    out += b"%d 0 obj\n" % n + objs[n] + b"\nendobj\n"
xo = len(out)
size = 6
out += b"xref\n0 %d\n" % size + b"0000000000 65535 f \n"
for n in range(1, size):
    out += (b"%010d 00000 n \n" % offs[n]) if n in offs else b"0000000000 65535 f \n"
out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (size, xo)
open(sys.argv[1], "wb").write(out)
PY
else
    echo "Skipping inherited-rotate-one-page.pdf (already exists)"
fi

# flpdf-0gyq: a null-resolving ref as an ARRAY element is resurrected by qpdf as
# an indirect null body object (NOT dropped, NOT inlined). Two equal-shape 1-page
# docs whose Catalog has /Arr [<ref> 8 0 R]: the FREE variant references obj 9
# (an explicit '0..0 00000 f' xref row, within /Size 10); the MISSING variant
# references obj 99 (beyond /Size, no row). qpdf's outputs are byte-identical
# (modulo the source ref number, normalised away) — both resurrect a null object.
for variant in free missing; do
    out="$FIX/resurrect-$variant-one-page.pdf"
    if [[ ! -f "$out" ]]; then
        echo "Generating resurrect-$variant-one-page.pdf ..."
        python3 - "$out" "$variant" <<'PY'
import sys
variant = sys.argv[2]
ref = b"9 0 R" if variant == "free" else b"99 0 R"
objs = {
    1: b"<< /Type /Catalog /Pages 2 0 R /Arr [ %s 8 0 R ] >>" % ref,
    2: b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources 5 0 R /Contents 6 0 R >>",
    5: b"<< /Font << /F1 8 0 R >> >>",
    8: b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
}
c = b"BT /F1 12 Tf 72 720 Td (P1) Tj ET"
objs[6] = b"<< /Length %d >>\nstream\n%s\nendstream" % (len(c), c)
out = bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
offs = {}
for n in [1, 2, 3, 5, 6, 8]:
    offs[n] = len(out)
    out += b"%d 0 obj\n" % n + objs[n] + b"\nendobj\n"
xo = len(out); size = 10
out += b"xref\n0 %d\n" % size + b"0000000000 65535 f \n"
for n in range(1, size):
    if n in offs:
        out += b"%010d 00000 n \n" % offs[n]
    elif n == 9 and variant == "free":
        out += b"0000000000 00000 f \n"
    else:
        out += b"0000000000 65535 f \n"
out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (size, xo)
open(sys.argv[1], "wb").write(out)
PY
    else
        echo "Skipping resurrect-$variant-one-page.pdf (already exists)"
    fi
done

if [[ ! -f "$FIX/one-page-enc-u.pdf" ]]; then
    echo "Generating one-page-enc-u.pdf ..."
    # AES-256 (R6) encrypted source for the overlay --password path. AES key
    # material is random => this fixture is NON-deterministic and is COMMITTED;
    # if regenerated, re-bless overlay/three-page-overlay-encrypted-source.pdf.
    qpdf --encrypt u o 256 -- --warning-exit-0 \
        "$FIX/one-page.pdf" "$FIX/one-page-enc-u.pdf"
else
    echo "Skipping one-page-enc-u.pdf (already exists)"
fi

if [[ ! -f "$FIX/one-page-r90.pdf" ]]; then
    echo "Generating one-page-r90.pdf ..."
    # +90-rotated single page; the Form /Matrix encodes the rotation so the
    # placement uses the matrix-transformed (visual) bbox. Deterministic.
    qpdf "$FIX/one-page.pdf" --rotate=+90:1 -- "$FIX/one-page-r90.pdf"
else
    echo "Skipping one-page-r90.pdf (already exists)"
fi

# Overlay byte-parity widening fixtures (flpdf-9hc.16.10). qpdf's CLI cannot add
# /UserUnit and there is no plain multi-stream-no-/Rotate corpus pinned to PDF
# 1.3, so both are hand-built (correct xref offsets) then normalised through
# `qpdf --force-version=1.3 --static-id` for a clean, deterministic, dest-version
# (three-page is 1.3) fixture. Pinning to 1.3 keeps the orthogonal source
# version-floor limitation out of the overlay byte-gate.
if [[ ! -f "$FIX/userunit-one-page.pdf" ]]; then
    echo "Generating userunit-one-page.pdf ..."
    # Single page with /UserUnit 2 and no /Rotate -> getFormXObjectForPage folds
    # the scale into the Form /Matrix ([2 0 0 2 0 0]).
    python3 - "$FIX/userunit-one-page.pdf" <<'PY'
import subprocess, sys, tempfile, os
objs = [
    b"<< /Type /Catalog /Pages 2 0 R >>",
    b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /UserUnit 2 "
    b"/Resources << /ProcSet [/PDF] >> /Contents 4 0 R >>",
]
content = b"0.5 g 100 100 200 200 re f"
objs.append(b"<< /Length %d >>\nstream\n%s\nendstream" % (len(content), content))
out = bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
offs = []
for i, body in enumerate(objs, 1):
    offs.append(len(out)); out += b"%d 0 obj\n%s\nendobj\n" % (i, body)
xs = len(out); n = len(objs) + 1
out += b"xref\n0 %d\n0000000000 65535 f \n" % n
for o in offs: out += b"%010d 00000 n \n" % o
out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (n, xs)
with tempfile.NamedTemporaryFile(suffix=".pdf", delete=False) as t:
    t.write(out); rough = t.name
subprocess.run(["qpdf", "--static-id", "--force-version=1.3", "--warning-exit-0",
                rough, sys.argv[1]], check=True)
os.unlink(rough)
PY
else
    echo "Skipping userunit-one-page.pdf (already exists)"
fi

if [[ ! -f "$FIX/multi-stream-one-page.pdf" ]]; then
    echo "Generating multi-stream-one-page.pdf ..."
    # Two-element /Contents array, no /Rotate; the first stream does not end in a
    # newline, so getFormXObjectForPage's pipeContentStreams inserts a single '\n'
    # between the two streams.
    python3 - "$FIX/multi-stream-one-page.pdf" <<'PY'
import subprocess, sys, tempfile, os
c1 = b"q 1 0 0 1 0 0 cm"
c2 = b"0.5 g 100 100 200 200 re f"
objs = [
    b"<< /Type /Catalog /Pages 2 0 R >>",
    b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
    b"/Resources << /ProcSet [/PDF] >> /Contents [4 0 R 5 0 R] >>",
    b"<< /Length %d >>\nstream\n%s\nendstream" % (len(c1), c1),
    b"<< /Length %d >>\nstream\n%s\nendstream" % (len(c2), c2),
]
out = bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
offs = []
for i, body in enumerate(objs, 1):
    offs.append(len(out)); out += b"%d 0 obj\n%s\nendobj\n" % (i, body)
xs = len(out); n = len(objs) + 1
out += b"xref\n0 %d\n0000000000 65535 f \n" % n
for o in offs: out += b"%010d 00000 n \n" % o
out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (n, xs)
with tempfile.NamedTemporaryFile(suffix=".pdf", delete=False) as t:
    t.write(out); rough = t.name
subprocess.run(["qpdf", "--static-id", "--force-version=1.3", "--warning-exit-0",
                rough, sys.argv[1]], check=True)
os.unlink(rough)
PY
else
    echo "Skipping multi-stream-one-page.pdf (already exists)"
fi

# Swapped-box overlay fixtures (flpdf-lkk7). A reversed page box (llx>urx AND
# lly>ury) must be read like qpdf getArrayAsRectangle (min/max normalized) for all
# placement geometry. qpdf preserves the reversed /MediaBox array verbatim through a
# rewrite (it only normalizes at the getArrayAsRectangle read sites), so forcing the
# fixture to PDF 1.3 (== one-page.pdf source) keeps the reversed box intact while
# pinning the output version. Two fixtures:
#   - swapped-box-one-page.pdf:     reversed box, no /Rotate (exercises the placement
#     rect normalization when overlaid).
#   - swapped-box-r90-one-page.pdf: reversed box + /Rotate 90 (adds the dest inverse
#     tmatrix dims and, when used as the source, the Form /Matrix dims).
for swap_spec in "swapped-box-one-page.pdf:" "swapped-box-r90-one-page.pdf:/Rotate 90 "; do
    swap_name="${swap_spec%%:*}"
    swap_rotate="${swap_spec#*:}"
    if [[ ! -f "$FIX/$swap_name" ]]; then
        echo "Generating $swap_name ..."
        python3 - "$FIX/$swap_name" "$swap_rotate" <<'PY'
import subprocess, sys, tempfile, os
rotate = sys.argv[2].encode()
objs = [
    b"<< /Type /Catalog /Pages 2 0 R >>",
    b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    b"<< /Type /Page /Parent 2 0 R /MediaBox [612 792 0 0] " + rotate +
    b"/Resources << /ProcSet [/PDF] >> /Contents 4 0 R >>",
]
content = b"0.5 g 100 100 200 200 re f"
objs.append(b"<< /Length %d >>\nstream\n%s\nendstream" % (len(content), content))
out = bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
offs = []
for i, body in enumerate(objs, 1):
    offs.append(len(out)); out += b"%d 0 obj\n%s\nendobj\n" % (i, body)
xs = len(out); n = len(objs) + 1
out += b"xref\n0 %d\n0000000000 65535 f \n" % n
for o in offs: out += b"%010d 00000 n \n" % o
out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (n, xs)
with tempfile.NamedTemporaryFile(suffix=".pdf", delete=False) as t:
    t.write(out); rough = t.name
subprocess.run(["qpdf", "--static-id", "--force-version=1.3", "--warning-exit-0",
                rough, sys.argv[1]], check=True)
os.unlink(rough)
PY
    else
        echo "Skipping $swap_name (already exists)"
    fi
done

# No-stream multipage fixtures for NON-linearized --object-streams=generate
# byte-parity (flpdf-g6hb.1). Every reachable object is an ObjStm-eligible dict
# (no content streams), so the output body is just the ObjStm container(s) plus
# the xref stream — isolating the generate-mode numbering (container-first,
# members ascending-source, even split) from plain-object emission.
#  - 5-page natural: 7 eligible => 1 container (n<=100 single-stream shape).
#  - 130-page reverse: 132 eligible => 2 containers of 66 (ceil(n/100) even
#    split); /Kids listed in descending object number so the getCompressibleObjGens
#    DFS grouping differs from numeric order.
if [[ ! -f "$FIX/objstm-gen-nostream-5.pdf" ]]; then
    echo "Generating objstm-gen-nostream-5.pdf ..."
    python3 "$ROOT/docs/plans/tools/gen_multipage.py" 5 natural \
        > "$FIX/objstm-gen-nostream-5.pdf"
else
    echo "Skipping objstm-gen-nostream-5.pdf (already exists)"
fi

if [[ ! -f "$FIX/objstm-gen-nostream-130rev.pdf" ]]; then
    echo "Generating objstm-gen-nostream-130rev.pdf ..."
    python3 "$ROOT/docs/plans/tools/gen_multipage.py" 130 reverse \
        > "$FIX/objstm-gen-nostream-130rev.pdf"
else
    echo "Skipping objstm-gen-nostream-130rev.pdf (already exists)"
fi

# Linearized generate-mode >cap fixtures (flpdf-g6hb.2). Each forces a distinct
# qpdf even-split + part-routing scenario:
#  - sharedfonts-100: 104 first-page-shared dicts => 2 containers (50+51), both part6.
#  - cap-boundary-199: 199 fonts + /Pages = 200 first-page-shared members (exact
#                     multiple of the 100 cap) => even-split 3 containers
#                     (66+68+66), all part6. The ihb.3 stranded-container
#                     boundary: greedy chunks(cap) would mis-split as 100+100.
#  - mixed-60-70:     first-page-shared + page-1-only => part6 + part7 containers.
#  - threepage-2-120: fonts shared by pages 1&2 (not page 0) => part6 + part8.
#  - disc-2-250-2:    pure part7 container + a part8 uncompressed Form XObject
#                     (the renumber finding-4 discriminator).
#  - openaction-80-80: catalog /OpenAction -> 80 od-only font dicts reachable
#                     only from the root /OpenAction key => qpdf in_open_document
#                     (lc_open_document, part4, first half), plus 80 first-page
#                     shared fonts. Forces the obj_user open_document category.
#  - outlines-80-80:  catalog /Outlines -> outline dict + 80 items reachable only
#                     from the root /Outlines key => qpdf in_outlines (lc_outlines,
#                     part9 second half via pushOutlinesToPart, with the Outlines
#                     hint table + hint dict /O), plus 80 first-page shared fonts.
#  - outline-od-shared-stream: a /JS action stream reachable from BOTH /OpenAction
#                     and an outline item's /A. qpdf orders in_outlines above
#                     in_open_document (lc_outlines wins), and the stream is
#                     ineligible for ObjStm, so qpdf emits it plain in part9 AFTER
#                     the outline container. Discriminates step-6b OD/outline
#                     precedence and the second-half post-container plain ordering.
#  - useoutline-od-shared-stream (flpdf-q9o3): the /PageMode /UseOutlines sibling of
#                     outline-od-shared-stream. The outline objects (and the
#                     ineligible OD+outline /JS stream) route to qpdf part6 (first
#                     half, BEFORE /E) instead of part9. qpdf numbers the ineligible
#                     stream AFTER its part6 ObjStm container, so it is a first-half
#                     post-container plain object — the mirror of the second-half
#                     post-plain pass. Discriminates place_objstm_members_per_half's
#                     first-half post-container plain ordering.
#  - outlines-otherpage-2-60-20 (flpdf-7aek): one ObjStm container co-locates
#                     /Outlines items (in_outlines => part9, no /UseOutlines) with
#                     page-1&2-shared fonts (part8). Outline priority routes the
#                     container to part9; its part8 fonts must NOT appear as part8
#                     Shared Object Hint Table entries. Sized single-container
#                     (eligible 85 < 100) to isolate the SOHT bug from the
#                     even-split page-dict-erasure boundary divergence (flpdf-g1eu).
#  - outlines-otherpage-0-60-20 (flpdf-7aek, Codex P2): same with P0=0 so page 0
#                     has NO ObjStm-eligible private member => the part9 container
#                     has no first-page member. part8_container_nums would re-add it
#                     (enumeration tail) and over-count first_page_entries; both
#                     canonical_shared_hints and from_plan must exclude rest containers.
#  - outlines-otherpage-2-120-20 (flpdf-g1eu): the 2-container variant (eligible
#                     149 > 100 cap => even-split into a part9 mixed container
#                     (outline items + page-0 fonts + 47 shared fonts) and a part8
#                     pure-shared-font container. The even split yields the part9
#                     container FIRST (DFS-early outline items), but qpdf's strict
#                     part order (part8 before part9) emits the shared container
#                     first. Pins that second-half ObjStm containers are emitted in
#                     part rank order, not even-split order.
#  - outlines-otherpage-0-120-20 (flpdf-g1eu, flpdf-7aek forward flag): the
#                     2-container variant with P0=0, so the part9 mixed container
#                     has NO first-page member (page 0 has no ObjStm-eligible
#                     fonts). Confirms the part-rank emission order AND that the
#                     no-first-page-member part9 container does NOT leak into the
#                     Shared Object Hint Table enumeration tail (the flpdf-7aek
#                     guards + part-rank ordering already keep it byte-identical;
#                     no extra part9 enumeration-tail guard is needed).
#  - otherpage-others-48-50 (flpdf-pn7h): a 2-container part7/part9 layout. Page 0
#                     is fontless; page 1 has 48 private fonts, page 2 has 50. The
#                     even split yields C1={Pages node + 48 page-1 fonts} and C2={50
#                     page-2 fonts}. C1's union has other_pages=={1} AND others>0 (the
#                     /Pages tree node, ou_root_key "/Pages") => qpdf lc_other (part9);
#                     C2 has other_pages=={2}, others==0 => lc_other_page_private
#                     (part7). qpdf orders/numbers C2 (part7) before C1 (part9).
#                     Before flpdf-pn7h BOTH route_objstm_containers (other_pages==1
#                     alone) AND second_half_container_anchors (page-private member
#                     => part7) ignored the `others` gate and diverged. Distinct from
#                     the outlines-otherpage part8/part9 fixtures above: this is the
#                     part7 (other-page-private) `others` gate.
#  - otherpage-shared-docother (flpdf-w0vu): the part8 sibling of otherpage-others.
#                     Page 0 fontless; page 1 has 48 private fonts; page 2 has 53,
#                     whose first font B* is ALSO a catalog custom key /Custom (a
#                     document-`others` ref sorting before /Pages so the DFS co-locates
#                     it in the first even-split container with the page-1 fonts). The
#                     container CX={B*, /Pages node, 48 page-1 fonts} has other_pages==
#                     {1,2} => route_objstm_containers = lc_other_page_shared (part8),
#                     but second_half_container_anchors sees pages=={1} + rest => part9
#                     via its `!rest` gate: the two classifiers DRIFT part8 vs part9.
#                     Plus a plain part8 XObject (shared by pages 1&2) and a plain part9
#                     stream (catalog /Zzz) so the buggy part9 anchor targets a real
#                     part9 object. Byte-identical to qpdf 11.9.0 anyway (route drives
#                     numbering; part9 plain is post-container, part8 is the last
#                     pre-container part, so the mislabeled container lands at the same
#                     slot) — pins that the drift stays byte-invisible (regression guard).
#  - otherpage-pages-200-100 (flpdf-lz4a): page 0 is fontless, page 1 owns 200
#                     private fonts, and page 2 owns 100. The global split produces
#                     separate part7 containers for page 1 and page 2 with a mixed
#                     part8 container between them in split order; qpdf emits the
#                     part7 containers page-by-page.
#  - part9-categories-74-225 (flpdf-lz4a): the DFS visits 74 outline items before
#                     the Pages tree and a 225-object /Zzz rest chain. The split
#                     creates a Pages/rest container, an outline container, and two
#                     remaining-rest containers; qpdf's part9 order is Pages/rest,
#                     outlines, remaining rest. This is the category-order boundary
#                     that requires Generate rest-batch sorting.
#  - part9-categories-thumb-74-225 (flpdf-lz4a): the same category fixture with
#                     one thumbnail shared by both pages; its /Meta edge reaches
#                     /Zzz, so the shared-thumbnail union also has document-other.
#                     qpdf's thumbs>1 arm still precedes outlines, and the plain
#                     thumbnail stream itself precedes the ObjStm containers.
#  - part9-pages-shared-thumb-74-225 (flpdf-lz4a): the same pages/outlines/rest
#                     shape without /Meta; qpdf keeps the Pages container in
#                     lc_other, then the plain shared thumbnail, before outlines.
#  - thumbnail-catalog-other (flpdf-lz4a): one page's thumbnail is also reached
#                     through Catalog /ZExtra. Its thumbs==1 + others>0 union is
#                     lc_other, so the plain image belongs after the Pages batch.
declare -A G6HB2_FIX=(
    [objstm-lin-sharedfonts-100]="gen_shared_fonts.py 100"
    [objstm-lin-cap-boundary-199]="gen_shared_fonts.py 199"
    [objstm-lin-mixed-60-70]="gen_mixed_shared.py 60 70"
    [objstm-lin-threepage-2-120]="gen_three_page_shared.py 2 120"
    [objstm-lin-disc-2-250-2]="gen_part7_part8_discriminator.py 2 250 2"
    [objstm-lin-openaction-80-80]="gen_open_action_gap.py 80 80"
    [objstm-lin-openaction-multi-od]="gen_openaction_multi_od.py"
    [objstm-lin-outlines-80-80]="gen_outlines_gap.py 80 80"
    [objstm-lin-outlines-80-200]="gen_outlines_gap.py 80 200"
    [objstm-lin-useoutlines-80-80]="gen_outlines_gap.py 80 80 --use-outlines"
    [objstm-lin-outlines-shared-page-80-80]="gen_outlines_shared_page.py 80 80"
    [objstm-lin-useoutlines-shared-page-80-80]="gen_outlines_shared_page.py 80 80 --use-outlines"
    [objstm-lin-outlines-coloc-200-20]="gen_outlines_gap.py 200 20"
    [objstm-lin-outlines-otherpage-2-60-20]="gen_outlines_otherpage_shared.py 2 60 20"
    [objstm-lin-outlines-otherpage-0-60-20]="gen_outlines_otherpage_shared.py 0 60 20"
    [objstm-lin-outlines-otherpage-2-120-20]="gen_outlines_otherpage_shared.py 2 120 20"
    [objstm-lin-outlines-otherpage-0-120-20]="gen_outlines_otherpage_shared.py 0 120 20"
    [objstm-lin-otherpage-others-48-50]="gen_otherpage_others_private.py 48 50"
    [objstm-lin-otherpage-private-250-0]="gen_otherpage_others_private.py 250 0"
    [objstm-lin-otherpage-pages-200-100]="gen_otherpage_others_private.py 200 100"
    [objstm-lin-outlines-multi-1-250]="gen_outlines_gap.py 1 250"
    [objstm-lin-part9-categories-74-225]="gen_part9_categories.py 74 225"
    [objstm-lin-part9-categories-thumb-74-225]="gen_part9_categories.py 74 225 1"
    [objstm-lin-part9-pages-shared-thumb-74-225]="gen_part9_categories.py 74 225 2"
    [objstm-lin-thumbnail-catalog-other]="gen_thumbnail_catalog_other.py"
    [objstm-lin-otherpage-shared-docother]="gen_otherpage_shared_docother.py 48 53 1 1"
    [objstm-lin-outline-od-shared-stream]="gen_outline_open_action_shared_stream.py"
    [objstm-lin-useoutline-od-shared-stream]="gen_outline_open_action_shared_stream.py --use-outlines"
    [objstm-lin-acroform-widget-page0-5-10]="gen_acroform_widget_page0.py 5 10"
    [objstm-lin-acroform-widget-ap-stream-page0]="gen_acroform_widget_ap_stream_page0.py"
    [objstm-lin-acroform-widget-page1-only]="gen_acroform_widget_page1_only.py"
    [objstm-lin-acroform-widget-page1-page2]="gen_acroform_widget_page1_page2.py"
    [objstm-lin-thumbnail-private-shared]="gen_thumbnail.py"
    [objstm-lin-thumb-firstpage-shared]="gen_thumbnail_firstpage_shared.py"
    [objstm-lin-od-indirect-length]="gen_od_indirect_length.py"
    [objstm-lin-od-indirect-length-flate]="gen_od_indirect_length.py --flate"
    [objstm-lin-page-contents-indirect-length]="gen_page_contents_indirect_length.py"
    [objstm-lin-page-contents-indirect-length-flate]="gen_page_contents_indirect_length.py --flate"
)
for stem in "${!G6HB2_FIX[@]}"; do
    if [[ ! -f "$FIX/$stem.pdf" ]]; then
        echo "Generating $stem.pdf ..."
        # shellcheck disable=SC2086
        python3 "$ROOT/docs/plans/tools/"${G6HB2_FIX[$stem]} > "$FIX/$stem.pdf"
    else
        echo "Skipping $stem.pdf (already exists)"
    fi
done

python3 "$ROOT/docs/plans/tools/gen_firstpage_objstm_container_order.py" \
    "$FIX/objstm-lin-firstpage-private-before-shared.pdf"

qpdf --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/objstm-lin-firstpage-private-before-shared.pdf" \
    "$FIX/objstm-lin-firstpage-private-before-shared-bearing.pdf"

python3 "$ROOT/docs/plans/tools/gen_otherpage_thumbnail_rest.py" \
    "$FIX/objstm-lin-otherpage-thumbnail-rest.pdf"
qpdf --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/objstm-lin-otherpage-thumbnail-rest.pdf" \
    "$FIX/objstm-lin-otherpage-thumbnail-rest-bearing.pdf"

python3 "$ROOT/docs/plans/tools/gen_thumbnail_user_order.py" \
    direct-descendant "$FIX/objstm-lin-thumb-direct-descendant.pdf"
qpdf --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/objstm-lin-thumb-direct-descendant.pdf" \
    "$FIX/objstm-lin-thumb-direct-descendant-bearing.pdf"

python3 "$ROOT/docs/plans/tools/gen_thumbnail_user_order.py" \
    first-edge-wins "$FIX/objstm-lin-thumb-first-edge-wins.pdf"
qpdf --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/objstm-lin-thumb-first-edge-wins.pdf" \
    "$FIX/objstm-lin-thumb-first-edge-wins-bearing.pdf"

python3 "$ROOT/docs/plans/tools/gen_thumbnail_user_order.py" \
    null-first-edge-wins "$FIX/null-visible-thumb-first-edge.pdf"
qpdf --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/null-visible-thumb-first-edge.pdf" \
    "$FIX/null-visible-thumb-first-edge-bearing.pdf"

python3 "$ROOT/docs/plans/tools/gen_od_indirect_length.py" --null-holder \
    > "$FIX/null-visible-stream-null-length.pdf"
python3 "$ROOT/docs/plans/tools/gen_null_length_framing.py" \
    "$FIX/null-length-framing-matrix.pdf" \
    "$FIX/null-length-framing-matrix-objstm.pdf"

# ObjStm-bearing variant of the cap-boundary-199 fixture (flpdf-ihb.4). The raw
# gen_shared_fonts.py 199 output has no source ObjStms, so --object-streams=preserve
# on it yields an empty plan. Re-encoding through --object-streams=generate produces
# 3 source ObjStm containers (68/67/68 members) so the preserve path has real source
# grouping to preserve at >cap. qpdf 11.9.0 does not support reading a PDF from stdin
# ("reading from stdin is not supported"), so the generator output is staged to a
# temp file rather than piped. --deterministic-id keeps the fixture byte-reproducible.
if [[ ! -f "$FIX/objstm-lin-cap-boundary-199-bearing.pdf" ]]; then
    echo "Generating objstm-lin-cap-boundary-199-bearing.pdf ..."
    bearing_src="$(mktemp)"
    python3 "$ROOT/docs/plans/tools/gen_shared_fonts.py" 199 > "$bearing_src"
    qpdf --object-streams=generate --deterministic-id --warning-exit-0 \
        "$bearing_src" "$FIX/objstm-lin-cap-boundary-199-bearing.pdf"
    rm -f "$bearing_src"
else
    echo "Skipping objstm-lin-cap-boundary-199-bearing.pdf (already exists)"
fi

# ObjStm-bearing form of the flpdf-w0vu drift fixture. The source container
# co-locates members with different classic ownership, so linearized Preserve
# must route the surviving container by qpdf's union of all member users rather
# than split it back into per-member parts.
if [[ ! -f "$FIX/objstm-lin-otherpage-shared-docother-bearing.pdf" ]]; then
    echo "Generating objstm-lin-otherpage-shared-docother-bearing.pdf ..."
    qpdf --object-streams=generate --deterministic-id --warning-exit-0 \
        "$FIX/objstm-lin-otherpage-shared-docother.pdf" \
        "$FIX/objstm-lin-otherpage-shared-docother-bearing.pdf"
else
    echo "Skipping objstm-lin-otherpage-shared-docother-bearing.pdf (already exists)"
fi

# --- hn1g.15: --remove-restrictions == qpdf disableDigitalSignatures fixtures ---
# All content-stream-free (deflate-independent). Pin the 3 qpdf --remove-restrictions cases:
#  perms-docmdp : catalog /Perms /DocMDP only (no AcroForm) -> /Perms removed, Sig GC'd
#  field-only   : AcroForm /Fields[sig], Sig not in /Annots -> /Fields[], field GC'd, SigFlags 0
#  widget       : Sig also referenced from page /Annots (merged) -> /Fields[], field survives as annot, Sig GC'd
if [[ ! -f "$FIX/perms-docmdp-one-page.pdf" ]]; then
    echo "Generating perms-docmdp-one-page.pdf ..."
    python3 - "$FIX/perms-docmdp-one-page.pdf" <<'PY'
import sys
objs = {
  1: b"<< /Type /Catalog /Pages 2 0 R /Perms << /DocMDP 4 0 R >> >>",
  2: b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
  3: b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
  4: b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /ByteRange [0 10 20 30] /Contents <00> >>",
}
order=[1,2,3,4]
out=bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n"); offs={}
for n in order: offs[n]=len(out); out+=b"%d 0 obj\n"%n+objs[n]+b"\nendobj\n"
xo=len(out); size=len(order)+1
out+=b"xref\n0 %d\n0000000000 65535 f \n"%size
for n in range(1,size): out+=b"%010d 00000 n \n"%offs[n]
out+=b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n"%(size,xo)
open(sys.argv[1],"wb").write(out)
PY
else
    echo "Skipping perms-docmdp-one-page.pdf (already exists)"
fi

if [[ ! -f "$FIX/acroform-sig-field-only.pdf" ]]; then
    echo "Generating acroform-sig-field-only.pdf ..."
    python3 - "$FIX/acroform-sig-field-only.pdf" <<'PY'
import sys
objs = {
  1: b"<< /Type /Catalog /Pages 2 0 R /AcroForm 4 0 R >>",
  2: b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
  3: b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
  4: b"<< /Fields [5 0 R] /SigFlags 3 >>",
  5: b"<< /FT /Sig /T (Approval) /V 6 0 R /Rect [0 0 0 0] >>",
  6: b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /ByteRange [0 10 20 30] /Contents <00> >>",
}
order=[1,2,3,4,5,6]
out=bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n"); offs={}
for n in order: offs[n]=len(out); out+=b"%d 0 obj\n"%n+objs[n]+b"\nendobj\n"
xo=len(out); size=len(order)+1
out+=b"xref\n0 %d\n0000000000 65535 f \n"%size
for n in range(1,size): out+=b"%010d 00000 n \n"%offs[n]
out+=b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n"%(size,xo)
open(sys.argv[1],"wb").write(out)
PY
else
    echo "Skipping acroform-sig-field-only.pdf (already exists)"
fi

if [[ ! -f "$FIX/acroform-sig-widget.pdf" ]]; then
    echo "Generating acroform-sig-widget.pdf ..."
    python3 - "$FIX/acroform-sig-widget.pdf" <<'PY'
import sys
objs = {
  1: b"<< /Type /Catalog /Pages 2 0 R /AcroForm 4 0 R >>",
  2: b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
  3: b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [5 0 R] >>",
  4: b"<< /Fields [5 0 R] /SigFlags 3 >>",
  5: b"<< /Type /Annot /Subtype /Widget /FT /Sig /T (Approval) /V 6 0 R /Rect [10 20 30 40] /P 3 0 R >>",
  6: b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /ByteRange [0 10 20 30] /Contents <00> >>",
}
order=[1,2,3,4,5,6]
out=bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n"); offs={}
for n in order: offs[n]=len(out); out+=b"%d 0 obj\n"%n+objs[n]+b"\nendobj\n"
xo=len(out); size=len(order)+1
out+=b"xref\n0 %d\n0000000000 65535 f \n"%size
for n in range(1,size): out+=b"%010d 00000 n \n"%offs[n]
out+=b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n"%(size,xo)
open(sys.argv[1],"wb").write(out)
PY
else
    echo "Skipping acroform-sig-widget.pdf (already exists)"
fi

# --- hn1g.15: getFormFields edge-case matrix (qpdf disableDigitalSignatures) ---
# Five more content-stream-free fixtures pinning the terminal-annotation-field
# selection qpdf's getFormFields() performs (fields from /AcroForm /Fields plus
# orphan page /Annots widgets, disabling those whose inherited /FT is /Sig):
#  nonterminal-parent   : /Sig parent w/ widget kid (parent non-terminal) -> KEPT
#  nonannotation-terminal: terminal /Sig field w/o /Rect//Subtype//AP      -> KEPT
#  orphan-widget         : /FT /Sig widget in /Annots, not in /Fields      -> DISABLED
#  unsigned-placeholder  : /FT /Sig widget, no /V//SigFlags//Perms         -> DISABLED
#  parent-pure-widget-kid: /Sig parent w/ pure-annotation kid (no /T//Parent) -> parent DISABLED
# Each uses the gap-aware xref helper (order=sorted, size=max+1, `f` rows for
# absent object numbers) so fixtures with an object-number hole stay valid.
if [[ ! -f "$FIX/acroform-sig-nonterminal-parent.pdf" ]]; then
    echo "Generating acroform-sig-nonterminal-parent.pdf ..."
    python3 - "$FIX/acroform-sig-nonterminal-parent.pdf" <<'PY'
import sys
objs = {
  1: b"<< /Type /Catalog /Pages 2 0 R /AcroForm 6 0 R >>",
  2: b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
  3: b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [5 0 R] >>",
  4: b"<< /FT /Sig /T (Sig1) /V 7 0 R /Kids [5 0 R] >>",
  5: b"<< /Type /Annot /Subtype /Widget /Rect [10 20 30 40] /P 3 0 R /Parent 4 0 R >>",
  6: b"<< /Fields [4 0 R] /SigFlags 3 >>",
  7: b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /ByteRange [0 10 20 30] /Contents <00> >>",
}
order=sorted(objs)
out=bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n"); offs={}
for n in order: offs[n]=len(out); out+=b"%d 0 obj\n"%n+objs[n]+b"\nendobj\n"
xo=len(out); size=max(order)+1
out+=b"xref\n0 %d\n0000000000 65535 f \n"%size
for n in range(1,size):
    out+=(b"%010d 00000 n \n"%offs[n]) if n in offs else b"0000000000 65535 f \n"
out+=b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n"%(size,xo)
open(sys.argv[1],"wb").write(out)
PY
else
    echo "Skipping acroform-sig-nonterminal-parent.pdf (already exists)"
fi

if [[ ! -f "$FIX/acroform-sig-nonannotation-terminal.pdf" ]]; then
    echo "Generating acroform-sig-nonannotation-terminal.pdf ..."
    python3 - "$FIX/acroform-sig-nonannotation-terminal.pdf" <<'PY'
import sys
objs = {
  1: b"<< /Type /Catalog /Pages 2 0 R /AcroForm 6 0 R >>",
  2: b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
  3: b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
  4: b"<< /FT /Sig /T (Sig1) /V 7 0 R >>",
  6: b"<< /Fields [4 0 R] /SigFlags 3 >>",
  7: b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /ByteRange [0 10 20 30] /Contents <00> >>",
}
order=sorted(objs)
out=bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n"); offs={}
for n in order: offs[n]=len(out); out+=b"%d 0 obj\n"%n+objs[n]+b"\nendobj\n"
xo=len(out); size=max(order)+1
out+=b"xref\n0 %d\n0000000000 65535 f \n"%size
for n in range(1,size):
    out+=(b"%010d 00000 n \n"%offs[n]) if n in offs else b"0000000000 65535 f \n"
out+=b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n"%(size,xo)
open(sys.argv[1],"wb").write(out)
PY
else
    echo "Skipping acroform-sig-nonannotation-terminal.pdf (already exists)"
fi

if [[ ! -f "$FIX/acroform-sig-orphan-widget.pdf" ]]; then
    echo "Generating acroform-sig-orphan-widget.pdf ..."
    python3 - "$FIX/acroform-sig-orphan-widget.pdf" <<'PY'
import sys
objs = {
  1: b"<< /Type /Catalog /Pages 2 0 R /AcroForm 6 0 R >>",
  2: b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
  3: b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [5 0 R] >>",
  5: b"<< /Type /Annot /Subtype /Widget /FT /Sig /T (Orphan) /V 7 0 R /Rect [10 20 30 40] /P 3 0 R >>",
  6: b"<< /Fields [] /SigFlags 3 >>",
  7: b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /ByteRange [0 10 20 30] /Contents <00> >>",
}
order=sorted(objs)
out=bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n"); offs={}
for n in order: offs[n]=len(out); out+=b"%d 0 obj\n"%n+objs[n]+b"\nendobj\n"
xo=len(out); size=max(order)+1
out+=b"xref\n0 %d\n0000000000 65535 f \n"%size
for n in range(1,size):
    out+=(b"%010d 00000 n \n"%offs[n]) if n in offs else b"0000000000 65535 f \n"
out+=b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n"%(size,xo)
open(sys.argv[1],"wb").write(out)
PY
else
    echo "Skipping acroform-sig-orphan-widget.pdf (already exists)"
fi

if [[ ! -f "$FIX/acroform-sig-unsigned-placeholder.pdf" ]]; then
    echo "Generating acroform-sig-unsigned-placeholder.pdf ..."
    python3 - "$FIX/acroform-sig-unsigned-placeholder.pdf" <<'PY'
import sys
objs = {
  1: b"<< /Type /Catalog /Pages 2 0 R /AcroForm 6 0 R >>",
  2: b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
  3: b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [5 0 R] >>",
  5: b"<< /Type /Annot /Subtype /Widget /FT /Sig /T (Unsigned) /Rect [10 20 30 40] /P 3 0 R >>",
  6: b"<< /Fields [5 0 R] >>",
}
order=sorted(objs)
out=bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n"); offs={}
for n in order: offs[n]=len(out); out+=b"%d 0 obj\n"%n+objs[n]+b"\nendobj\n"
xo=len(out); size=max(order)+1
out+=b"xref\n0 %d\n0000000000 65535 f \n"%size
for n in range(1,size):
    out+=(b"%010d 00000 n \n"%offs[n]) if n in offs else b"0000000000 65535 f \n"
out+=b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n"%(size,xo)
open(sys.argv[1],"wb").write(out)
PY
else
    echo "Skipping acroform-sig-unsigned-placeholder.pdf (already exists)"
fi

if [[ ! -f "$FIX/acroform-sig-parent-pure-widget-kid.pdf" ]]; then
    echo "Generating acroform-sig-parent-pure-widget-kid.pdf ..."
    python3 - "$FIX/acroform-sig-parent-pure-widget-kid.pdf" <<'PY'
import sys
objs = {
  1: b"<< /Type /Catalog /Pages 2 0 R /AcroForm 6 0 R >>",
  2: b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
  3: b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [5 0 R] >>",
  4: b"<< /FT /Sig /T (Sig1) /V 7 0 R /Kids [5 0 R] >>",
  5: b"<< /Type /Annot /Subtype /Widget /Rect [10 20 30 40] /P 3 0 R >>",
  6: b"<< /Fields [4 0 R] /SigFlags 3 >>",
  7: b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /ByteRange [0 10 20 30] /Contents <00> >>",
}
order=sorted(objs)
out=bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n"); offs={}
for n in order: offs[n]=len(out); out+=b"%d 0 obj\n"%n+objs[n]+b"\nendobj\n"
xo=len(out); size=max(order)+1
out+=b"xref\n0 %d\n0000000000 65535 f \n"%size
for n in range(1,size):
    out+=(b"%010d 00000 n \n"%offs[n]) if n in offs else b"0000000000 65535 f \n"
out+=b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n"%(size,xo)
open(sys.argv[1],"wb").write(out)
PY
else
    echo "Skipping acroform-sig-parent-pure-widget-kid.pdf (already exists)"
fi

# --- hn1g.15: sig-dict reachability + indirect /Fields edge cases ---
# Two more content-stream-free fixtures pinning qpdf's disableDigitalSignatures
# behaviour on two structural corner cases:
#  dss-shared     : the /V signature dict is ALSO referenced from catalog /DSS,
#                   so qpdf's write-time GC KEEPS it (only the field's /V is
#                   removed) -> sig dict survives, /DSS survives, /SigFlags 0.
#  indirect-fields: /AcroForm /Fields is an INDIRECT array (obj 8); qpdf erases
#                   items from that original array handle, so /Fields stays a
#                   reference and the referenced array object is mutated to [].
# Both use the gap-aware xref helper (obj 4 is absent).
if [[ ! -f "$FIX/acroform-sig-dss-shared.pdf" ]]; then
    echo "Generating acroform-sig-dss-shared.pdf ..."
    python3 - "$FIX/acroform-sig-dss-shared.pdf" <<'PY'
import sys
objs = {
  1: b"<< /Type /Catalog /Pages 2 0 R /AcroForm 6 0 R /DSS << /Sigs [7 0 R] >> >>",
  2: b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
  3: b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [5 0 R] >>",
  5: b"<< /Type /Annot /Subtype /Widget /FT /Sig /T (S) /V 7 0 R /Rect [10 20 30 40] /P 3 0 R >>",
  6: b"<< /Fields [5 0 R] /SigFlags 3 >>",
  7: b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /ByteRange [0 10 20 30] /Contents <00> >>",
}
order=sorted(objs)
out=bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n"); offs={}
for n in order: offs[n]=len(out); out+=b"%d 0 obj\n"%n+objs[n]+b"\nendobj\n"
xo=len(out); size=max(order)+1
out+=b"xref\n0 %d\n0000000000 65535 f \n"%size
for n in range(1,size):
    out+=(b"%010d 00000 n \n"%offs[n]) if n in offs else b"0000000000 65535 f \n"
out+=b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n"%(size,xo)
open(sys.argv[1],"wb").write(out)
PY
else
    echo "Skipping acroform-sig-dss-shared.pdf (already exists)"
fi

if [[ ! -f "$FIX/acroform-sig-indirect-fields.pdf" ]]; then
    echo "Generating acroform-sig-indirect-fields.pdf ..."
    python3 - "$FIX/acroform-sig-indirect-fields.pdf" <<'PY'
import sys
objs = {
  1: b"<< /Type /Catalog /Pages 2 0 R /AcroForm 6 0 R >>",
  2: b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
  3: b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [5 0 R] >>",
  5: b"<< /Type /Annot /Subtype /Widget /FT /Sig /T (S) /V 7 0 R /Rect [10 20 30 40] /P 3 0 R >>",
  6: b"<< /Fields 8 0 R /SigFlags 3 >>",
  7: b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /ByteRange [0 10 20 30] /Contents <00> >>",
  8: b"[5 0 R]",
}
order=sorted(objs)
out=bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n"); offs={}
for n in order: offs[n]=len(out); out+=b"%d 0 obj\n"%n+objs[n]+b"\nendobj\n"
xo=len(out); size=max(order)+1
out+=b"xref\n0 %d\n0000000000 65535 f \n"%size
for n in range(1,size):
    out+=(b"%010d 00000 n \n"%offs[n]) if n in offs else b"0000000000 65535 f \n"
out+=b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n"%(size,xo)
open(sys.argv[1],"wb").write(out)
PY
else
    echo "Skipping acroform-sig-indirect-fields.pdf (already exists)"
fi

if [[ ! -f "$FIX/no-stream-one-page.pdf" ]]; then
    echo "Generating no-stream-one-page.pdf ..."
    # flpdf-05jt: the degenerate 3-object catalog/pages/page shape with NO
    # /Contents and NO /Resources. Its linearized primary hint stream has the
    # same uncompressed bytes as qpdf's, so it isolates the DEFLATE-backend size
    # delta (miniz vs zlib) from any encoder divergence — a shape the
    # content-stream-carrying one/two/three-page corpus never exercised.
    python3 - "$FIX/no-stream-one-page.pdf" <<'PY'
import sys
objs = {
  1: b"<< /Type /Catalog /Pages 2 0 R >>",
  2: b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
  3: b"<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
}
order=sorted(objs)
out=bytearray(b"%PDF-1.4\n"); offs={}
for n in order: offs[n]=len(out); out+=b"%d 0 obj\n"%n+objs[n]+b"\nendobj\n"
xo=len(out); size=max(order)+1
out+=b"xref\n0 %d\n0000000000 65535 f \n"%size
for n in range(1,size):
    out+=(b"%010d 00000 n \n"%offs[n]) if n in offs else b"0000000000 65535 f \n"
out+=b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n"%(size,xo)
open(sys.argv[1],"wb").write(out)
PY
else
    echo "Skipping no-stream-one-page.pdf (already exists)"
fi

# --- flpdf-9hc.16.15: /Extensions /ADBE removal parity fixtures ---
# Hand-crafted source PDFs with malformed /ADBE (no /ExtensionLevel) so the
# strip trigger fires on plain rewrite. qpdf's CLI cannot inject an ADBE dict
# without a valid /ExtensionLevel, so we build the raw bytes directly.
# Content-stream-free → deflate-independent (no --features qpdf-zlib-compat
# needed to verify byte parity).

if [[ ! -f "$FIX/one-page-stale-adbe-no-ext.pdf" ]]; then
    echo "Generating one-page-stale-adbe-no-ext.pdf ..."
    python3 - "$FIX/one-page-stale-adbe-no-ext.pdf" <<'PY'
import sys
out_path = sys.argv[1]
body = bytearray(b"%PDF-1.4\n%\xbf\xf7\xa2\xfe\n")
objs = [
    b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R "
    b"/Extensions << /ADBE << /BaseVersion /1.4 >> >> >>\nendobj\n",
    b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n",
    b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> >>\nendobj\n",
]
offsets = []
for o in objs:
    offsets.append(len(body))
    body.extend(o)
startxref = len(body)
size = len(objs) + 1
body.extend(f"xref\n0 {size}\n0000000000 65535 f \n".encode())
for off in offsets:
    body.extend(f"{off:010} 00000 n \n".encode())
body.extend(
    f"trailer\n<< /Size {size} /Root 1 0 R >>\n"
    f"startxref\n{startxref}\n%%EOF\n".encode()
)
open(out_path, "wb").write(bytes(body))
PY
else
    echo "Skipping one-page-stale-adbe-no-ext.pdf (already exists)"
fi

if [[ ! -f "$FIX/one-page-stale-adbe-no-ext-vendor.pdf" ]]; then
    echo "Generating one-page-stale-adbe-no-ext-vendor.pdf ..."
    python3 - "$FIX/one-page-stale-adbe-no-ext-vendor.pdf" <<'PY'
import sys
out_path = sys.argv[1]
body = bytearray(b"%PDF-1.4\n%\xbf\xf7\xa2\xfe\n")
objs = [
    b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R "
    b"/Extensions << /ADBE << /BaseVersion /1.4 >> "
    b"/XYZW << /BaseVersion /1.4 /ExtensionLevel 1 >> >> >>\nendobj\n",
    b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n",
    b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> >>\nendobj\n",
]
offsets = []
for o in objs:
    offsets.append(len(body))
    body.extend(o)
startxref = len(body)
size = len(objs) + 1
body.extend(f"xref\n0 {size}\n0000000000 65535 f \n".encode())
for off in offsets:
    body.extend(f"{off:010} 00000 n \n".encode())
body.extend(
    f"trailer\n<< /Size {size} /Root 1 0 R >>\n"
    f"startxref\n{startxref}\n%%EOF\n".encode()
)
open(out_path, "wb").write(bytes(body))
PY
else
    echo "Skipping one-page-stale-adbe-no-ext-vendor.pdf (already exists)"
fi

# ---------------------------------------------------------------------------
# /ADBE INJECT source fixtures (flpdf-9hc.16.16)
# ---------------------------------------------------------------------------
# Three hand-crafted classic-1.3 PDFs exercising `inject_adbe_extension` (the
# WriteOptions::min_extension_level path, mirroring qpdf --min-version=1.7.8):
#   - one-page-no-ext.pdf:       Catalog has no /Extensions → fresh injection.
#   - one-page-xyzw-only.pdf:    /Extensions << /XYZW >> (direct) → /ADBE added
#                                before /XYZW (alphabetical), /XYZW preserved.
#   - one-page-ext-indirect.pdf: /Extensions 3 0 R, obj 3 = << /ADBE weak /ACRO >>
#                                → inlined onto Catalog, /ADBE overwritten,
#                                /ACRO preserved; obj 3 removed from body.
# `%%%%EOF` in the Python trailer literal is the correct escape for `%`-format
# (matches other `%`-format sites in this file); a bare `%%EOF` collapses to
# `%EOF` and produces a non-standard trailer marker.

if [[ ! -f "$FIX/one-page-no-ext.pdf" ]]; then
    echo "Generating one-page-no-ext.pdf ..."
    python3 - "$FIX/one-page-no-ext.pdf" <<'PY'
import sys
src = b"%PDF-1.3\n"
offs = []
offs.append(len(src))
src += b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n"
offs.append(len(src))
src += b"2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n"
xr = len(src)
src += b"xref\n0 3\n0000000000 65535 f \n"
for o in offs:
    src += ("%010d 00000 n \n" % o).encode()
src += ("trailer\n<< /Size 3 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % xr).encode()
open(sys.argv[1], "wb").write(src)
PY
else
    echo "Skipping one-page-no-ext.pdf (already exists)"
fi

if [[ ! -f "$FIX/one-page-xyzw-only.pdf" ]]; then
    echo "Generating one-page-xyzw-only.pdf ..."
    python3 - "$FIX/one-page-xyzw-only.pdf" <<'PY'
import sys
src = b"%PDF-1.3\n"
offs = []
offs.append(len(src))
src += (b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R "
        b"/Extensions << /XYZW << /BaseVersion /1.3 /ExtensionLevel 1 >> >> "
        b">>\nendobj\n")
offs.append(len(src))
src += b"2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n"
xr = len(src)
src += b"xref\n0 3\n0000000000 65535 f \n"
for o in offs:
    src += ("%010d 00000 n \n" % o).encode()
src += ("trailer\n<< /Size 3 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % xr).encode()
open(sys.argv[1], "wb").write(src)
PY
else
    echo "Skipping one-page-xyzw-only.pdf (already exists)"
fi

if [[ ! -f "$FIX/one-page-ext-indirect.pdf" ]]; then
    echo "Generating one-page-ext-indirect.pdf ..."
    python3 - "$FIX/one-page-ext-indirect.pdf" <<'PY'
import sys
src = b"%PDF-1.3\n"
offs = []
offs.append(len(src))
src += b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Extensions 3 0 R >>\nendobj\n"
offs.append(len(src))
src += b"2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n"
offs.append(len(src))
src += (b"3 0 obj\n<< /ADBE << /BaseVersion /1.7 /ExtensionLevel 3 >> "
        b"/ACRO << /BaseVersion /1.7 /ExtensionLevel 1 >> >>\nendobj\n")
xr = len(src)
src += b"xref\n0 4\n0000000000 65535 f \n"
for o in offs:
    src += ("%010d 00000 n \n" % o).encode()
src += ("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % xr).encode()
open(sys.argv[1], "wb").write(src)
PY
else
    echo "Skipping one-page-ext-indirect.pdf (already exists)"
fi

echo ""

# ---------------------------------------------------------------------------
# Phase 2: Generate reference outputs (always regenerate)
# ---------------------------------------------------------------------------

mkdir -p \
    "$REF/one-page" \
    "$REF/two-page" \
    "$REF/three-page" \
    "$REF/linearized-one-page" \
    "$REF/linearized-two-page" \
    "$REF/linearized-two-stream-overflow" \
    "$REF/compressed-metadata" \
    "$REF/pdfa-1b" \
    "$REF/pdfa-2b" \
    "$REF/pdfa-3b" \
    "$REF/encrypted-r4-three-page" \
    "$REF/encrypted-recovered-eol" \
    "$REF/attachment-two-page" \
    "$REF/lone-flate-l9" \
    "$REF/qdf-contents-ref-array" \
    "$REF/objstm-gen-nostream-5" \
    "$REF/objstm-gen-nostream-130rev"

echo "=== Generating reference outputs ==="

mkdir -p \
    "$REF/null-visible-matrix" \
    "$REF/null-visible-split-boundary" \
    "$REF/null-visible-stale-generation" \
    "$REF/null-visible-stale-generation-objstm" \
    "$REF/null-visible-matrix-objstm" \
    "$REF/null-visible-cycle" \
    "$REF/null-visible-preserve-mixed" \
    "$REF/null-visible-preserve-unreachable" \
    "$REF/null-visible-preserve-empty-removed" \
    "$REF/null-visible-preserve-over-100" \
    "$REF/null-visible-preserve-signature" \
    "$REF/null-visible-preserve-signature-null-fields"

qpdf --object-streams=disable --static-id --warning-exit-0 \
    "$FIX/null-visible-matrix.pdf" \
    "$REF/null-visible-matrix/disable.pdf"
qpdf --object-streams=generate --static-id --warning-exit-0 \
    "$FIX/null-visible-matrix.pdf" \
    "$REF/null-visible-matrix/generate.pdf"
qpdf --object-streams=generate --static-id --warning-exit-0 \
    "$FIX/null-visible-split-boundary.pdf" \
    "$REF/null-visible-split-boundary/generate.pdf"
qpdf --object-streams=generate --static-id --warning-exit-0 \
    "$FIX/null-visible-stale-generation.pdf" \
    "$REF/null-visible-stale-generation/generate.pdf"
qpdf --object-streams=disable --static-id --warning-exit-0 \
    "$FIX/null-visible-stale-generation.pdf" \
    "$REF/null-visible-stale-generation/disable.pdf"
qpdf --object-streams=preserve --static-id --warning-exit-0 \
    "$FIX/null-visible-stale-generation.pdf" \
    "$REF/null-visible-stale-generation/preserve.pdf"
qpdf --object-streams=preserve --static-id --warning-exit-0 \
    "$FIX/null-visible-stale-generation-objstm.pdf" \
    "$REF/null-visible-stale-generation-objstm/preserve.pdf"
for mode in preserve uncompress compress; do
    qpdf --object-streams=generate --stream-data="$mode" --static-id --warning-exit-0 \
        "$FIX/null-visible-stale-generation.pdf" \
        "$REF/null-visible-stale-generation/stream-$mode.pdf"
    qpdf --object-streams=preserve --stream-data="$mode" --static-id --warning-exit-0 \
        "$FIX/null-visible-preserve-signature-null-fields.pdf" \
        "$REF/null-visible-preserve-signature-null-fields/stream-$mode.pdf"
done
qpdf --object-streams=generate --compress-streams=n --static-id --warning-exit-0 \
    "$FIX/null-visible-stale-generation.pdf" \
    "$REF/null-visible-stale-generation/compress-streams-n.pdf"
qpdf --object-streams=preserve --compress-streams=n --static-id --warning-exit-0 \
    "$FIX/null-visible-preserve-signature-null-fields.pdf" \
    "$REF/null-visible-preserve-signature-null-fields/compress-streams-n.pdf"
qpdf --object-streams=preserve --static-id --warning-exit-0 \
    "$FIX/null-visible-matrix-objstm.pdf" \
    "$REF/null-visible-matrix-objstm/preserve.pdf"
qpdf --linearize --object-streams=disable --deterministic-id --warning-exit-0 \
    "$FIX/null-visible-matrix.pdf" \
    "$REF/null-visible-matrix/linearize.pdf"
qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/null-visible-matrix.pdf" \
    "$REF/null-visible-matrix/linearize-objstm.pdf"
qpdf --linearize --object-streams=preserve --deterministic-id --warning-exit-0 \
    "$FIX/null-visible-matrix-objstm.pdf" \
    "$REF/null-visible-matrix-objstm/linearize-objstm-preserve.pdf"
qpdf --linearize --object-streams=preserve --deterministic-id --warning-exit-0 \
    "$FIX/null-visible-stale-generation-objstm.pdf" \
    "$REF/null-visible-stale-generation-objstm/linearize-objstm-preserve.pdf"
qpdf --object-streams=disable --static-id --warning-exit-0 \
    "$FIX/null-visible-cycle.pdf" \
    "$REF/null-visible-cycle/disable.pdf"
qpdf --check --warning-exit-0 "$REF/null-visible-matrix/disable.pdf"
qpdf --check --warning-exit-0 "$REF/null-visible-matrix/generate.pdf"
qpdf --check --warning-exit-0 \
    "$REF/null-visible-split-boundary/generate.pdf"
qpdf --check --warning-exit-0 \
    "$REF/null-visible-stale-generation/generate.pdf"
qpdf --check --warning-exit-0 "$REF/null-visible-matrix-objstm/preserve.pdf"
qpdf --check-linearization "$REF/null-visible-matrix/linearize.pdf"
qpdf --check-linearization "$REF/null-visible-matrix/linearize-objstm.pdf"
qpdf --check-linearization \
    "$REF/null-visible-matrix-objstm/linearize-objstm-preserve.pdf"
qpdf --check-linearization \
    "$REF/null-visible-stale-generation-objstm/linearize-objstm-preserve.pdf"
qpdf --check --warning-exit-0 "$REF/null-visible-cycle/disable.pdf"
qpdf --object-streams=preserve --static-id --warning-exit-0 \
    "$FIX/null-visible-preserve-mixed.pdf" \
    "$REF/null-visible-preserve-mixed/preserve.pdf"
qpdf --object-streams=preserve --static-id --warning-exit-0 \
    "$FIX/null-visible-preserve-unreachable.pdf" \
    "$REF/null-visible-preserve-unreachable/preserve.pdf"
qpdf --object-streams=preserve --static-id --warning-exit-0 \
    "$FIX/null-visible-preserve-empty-removed.pdf" \
    "$REF/null-visible-preserve-empty-removed/preserve.pdf"
qpdf --object-streams=preserve --deterministic-id --warning-exit-0 \
    "$FIX/null-visible-preserve-empty-removed.pdf" \
    "$REF/null-visible-preserve-empty-removed/deterministic-id.pdf"
qpdf --object-streams=preserve --static-id --warning-exit-0 \
    "$FIX/null-visible-preserve-over-100.pdf" \
    "$REF/null-visible-preserve-over-100/preserve.pdf"
qpdf --object-streams=preserve --static-id --warning-exit-0 \
    "$FIX/null-visible-preserve-signature.pdf" \
    "$REF/null-visible-preserve-signature/preserve.pdf"
qpdf --object-streams=preserve --static-id --warning-exit-0 \
    "$FIX/null-visible-preserve-signature-null-fields.pdf" \
    "$REF/null-visible-preserve-signature-null-fields/preserve.pdf"
qpdf --object-streams=generate --static-id --warning-exit-0 \
    "$FIX/null-visible-preserve-signature-null-fields.pdf" \
    "$REF/null-visible-preserve-signature-null-fields/generate.pdf"
qpdf --check --warning-exit-0 "$REF/null-visible-preserve-mixed/preserve.pdf"
qpdf --check --warning-exit-0 "$REF/null-visible-preserve-unreachable/preserve.pdf"
qpdf --check --warning-exit-0 "$REF/null-visible-preserve-empty-removed/preserve.pdf"
qpdf --check --warning-exit-0 \
    "$REF/null-visible-preserve-empty-removed/deterministic-id.pdf"
qpdf --check --warning-exit-0 "$REF/null-visible-preserve-over-100/preserve.pdf"
qpdf --check --warning-exit-0 "$REF/null-visible-preserve-signature/preserve.pdf"
qpdf --check --warning-exit-0 \
    "$REF/null-visible-preserve-signature-null-fields/preserve.pdf"
qpdf --check --warning-exit-0 \
    "$REF/null-visible-preserve-signature-null-fields/generate.pdf"

# --- one-page: plain, static-id, linearize ---
qpdf --deterministic-id --warning-exit-0 \
    "$FIX/one-page.pdf" "$REF/one-page/plain.pdf"
echo "one-page/plain.pdf"

qpdf --static-id --warning-exit-0 \
    "$FIX/one-page.pdf" "$REF/one-page/static-id.pdf"
echo "one-page/static-id.pdf"

# Cleartext /Metadata is fully decoded and emitted without a filter, including
# when the input XMP packet is Flate-compressed.
qpdf --static-id --warning-exit-0 \
    "$FIX/compressed-metadata.pdf" "$REF/compressed-metadata/static-id.pdf"
echo "compressed-metadata/static-id.pdf"
qpdf --check "$REF/compressed-metadata/static-id.pdf"

# Synthetic PDF/A preservation fixtures exercise reachable catalog/structure
# graphs and stream policy; they do not validate PDF/A conformance.
for part in 1 2 3; do
    stem="pdfa-${part}b"
    qpdf --static-id --warning-exit-0 \
        "$FIX/${stem}.pdf" "$REF/${stem}/static-id.pdf"
    echo "${stem}/static-id.pdf"
    qpdf --check "$REF/${stem}/static-id.pdf"
done

qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/one-page.pdf" "$REF/one-page/linearize.pdf"
echo "one-page/linearize.pdf"

# Relinearize a qpdf-produced two-page source to exercise page-closure GC.
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/linearized-two-page.pdf" "$REF/linearized-two-page/linearize.pdf"
echo "linearized-two-page/linearize.pdf"
qpdf --check-linearization "$REF/linearized-two-page/linearize.pdf"

# qpdf 11.9.0 reads both primary and overflow streams from this hand-authored
# four-item /H source, but its writer emits only a primary hint stream.
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/linearized-two-stream-overflow.pdf" \
    "$REF/linearized-two-stream-overflow/linearize.pdf"
echo "linearized-two-stream-overflow/linearize.pdf"
qpdf --check-linearization "$REF/linearized-two-stream-overflow/linearize.pdf"

# --- objstm-lin-part9-head-anchor: the part-9 `lc_other` set is ordered
# stream (obj 1), preserved object stream (obj 2), page tree (obj 8). qpdf puts
# the page tree at the head of part 9 and the rest in object order, so the
# container must anchor after obj 1, not after the promoted page tree. ---
mkdir -p "$REF/objstm-lin-part9-head-anchor"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/objstm-lin-part9-head-anchor.pdf" \
    "$REF/objstm-lin-part9-head-anchor/linearize.pdf"
echo "objstm-lin-part9-head-anchor/linearize.pdf"
qpdf --check-linearization "$REF/objstm-lin-part9-head-anchor/linearize.pdf"

# --- objstm-lin-part9-head-tiebreak: the page-tree head group holds both a
# preserved container (obj 2, carrying the intermediate /Pages node obj 6) and
# the plain root node (obj 8), so the group needs its source-number order. ---
mkdir -p "$REF/objstm-lin-part9-head-tiebreak"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/objstm-lin-part9-head-tiebreak.pdf" \
    "$REF/objstm-lin-part9-head-tiebreak/linearize.pdf"
echo "objstm-lin-part9-head-tiebreak/linearize.pdf"
qpdf --check-linearization "$REF/objstm-lin-part9-head-tiebreak/linearize.pdf"

# --- objstm-lin-part9-head-container-order: plain page-tree nodes on both
# sides of the preserved container, so the container's own source number
# decides where it lands inside the head group. ---
mkdir -p "$REF/objstm-lin-part9-head-container-order"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/objstm-lin-part9-head-container-order.pdf" \
    "$REF/objstm-lin-part9-head-container-order/linearize.pdf"
echo "objstm-lin-part9-head-container-order/linearize.pdf"
qpdf --check-linearization "$REF/objstm-lin-part9-head-container-order/linearize.pdf"

# --- linearize-indirect-extensions: qpdf's prepareFileForWrite directizes an
# indirect Catalog /Extensions dictionary before optimization, then the
# linearized writer replaces /ADBE while preserving the /XYZW developer prefix.
# This is the active .3.2.8.18 catalog-resolution boundary. ---
mkdir -p "$REF/linearize-indirect-extensions"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/linearize-indirect-extensions.pdf" \
    "$REF/linearize-indirect-extensions/linearize.pdf"
echo "linearize-indirect-extensions/linearize.pdf"
qpdf --static-id --warning-exit-0 \
    "$FIX/linearize-indirect-extensions.pdf" \
    "$REF/linearize-indirect-extensions/adbe-preserve.pdf"
echo "linearize-indirect-extensions/adbe-preserve.pdf"

# --- shared-page-two-parents: the same /Page leaf is a kid of two different
# /Pages parents that carry different inherited /Rotate (A: 90, B: 180). qpdf's
# cache()/getAllPagesInternal clones the 2nd occurrence into a new page object;
# the original inherits /Rotate 90 and the clone inherits /Rotate 180, with the
# clone keeping the original leaf's /Parent (no flatten in the clone arm). qpdf
# warns ("appears more than once ... creating a new page object as a copy"), so
# --warning-exit-0 keeps the golden reproducible (flpdf-52md). ---
mkdir -p "$REF/shared-page-two-parents"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/shared-page-two-parents.pdf" "$REF/shared-page-two-parents/linearize.pdf"
echo "shared-page-two-parents/linearize.pdf"

# --- shared-page-two-parents-pushmint: as above, but parent A also carries a
# DIRECT (non-scalar) /Resources that the inherited-attribute push mints into a
# new indirect object. Pins the relative object-number ordering of the clone
# (minted first, in the cache()-equivalent pass) vs the push-mint (flpdf-52md). ---
mkdir -p "$REF/shared-page-two-parents-pushmint"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/shared-page-two-parents-pushmint.pdf" \
    "$REF/shared-page-two-parents-pushmint/linearize.pdf"
echo "shared-page-two-parents-pushmint/linearize.pdf"

# --- shared-page-two-parents-reconstructed: the shared-leaf fixture with a
# damaged startxref, forcing qpdf-style xref reconstruction on open. qpdf 11.9.0's
# getAllPagesInternal has NO reconstruction gate (QPDF_pages.cc:77-138), so it
# STILL clones the duplicate leaf; this pins flpdf's gate-free repair on the
# reconstructed-xref path (flpdf-s5i2). --warning-exit-0 absorbs the
# reconstruction warnings. ---
mkdir -p "$REF/shared-page-two-parents-reconstructed"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/shared-page-two-parents-reconstructed.pdf" \
    "$REF/shared-page-two-parents-reconstructed/linearize.pdf"
echo "shared-page-two-parents-reconstructed/linearize.pdf"

# --- mistyped-page-tree: interior node /Type != /Pages and leaf /Type != /Page;
# qpdf 11.9.0 getAllPagesInternal overrides both (QPDF_pages.cc:89-92, 131-134)
# (flpdf-nd38 repair 2). ---
mkdir -p "$REF/mistyped-page-tree"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/mistyped-page-tree.pdf" "$REF/mistyped-page-tree/linearize.pdf"
echo "mistyped-page-tree/linearize.pdf"

# --- missing-mediabox-leaf: leaf with no /MediaBox and no ancestor /MediaBox;
# qpdf 11.9.0 getAllPagesInternal defaults it to [0 0 612 792]
# (QPDF_pages.cc:104-112) (flpdf-nd38 repair 3). ---
mkdir -p "$REF/missing-mediabox-leaf"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/missing-mediabox-leaf.pdf" "$REF/missing-mediabox-leaf/linearize.pdf"
echo "missing-mediabox-leaf/linearize.pdf"

# --- deep-nesting-257-resources: one page whose direct /Resources holds, under /Deep, a
# 257-level nested array (below qpdf's parser limit, QPDFParser.cc:290
# `stack.size() > 499`) and a direct Catalog /Outlines that optimization
# promotes. qpdf 11.9.0 has no writer/optimization nesting limit, so it
# linearizes this input; pins the removal of flpdf's former 256-level
# graph-walker cap (flpdf-njiz). ---
mkdir -p "$REF/deep-nesting-257-resources"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/deep-nesting-257-resources.pdf" \
    "$REF/deep-nesting-257-resources/linearize.pdf"
echo "deep-nesting-257-resources/linearize.pdf"

# --- shared-leaf-mediabox-default: a /Page leaf shared by two /Pages parents
# where only parent A carries a /MediaBox. This makes qpdf 11.9.0's
# MediaBox-default-BEFORE-clone ordering observable (QPDF_pages.cc:104-112 before
# :119-130): the shared original is defaulted to [0 0 612 792] on its 2nd visit
# (via the /MediaBox-less parent B) and the minted clone inherits it, so BOTH
# pages end up [0 0 612 792] (flpdf-nd38 repair 3 ordering guard). ---
mkdir -p "$REF/shared-leaf-mediabox-default"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/shared-leaf-mediabox-default.pdf" "$REF/shared-leaf-mediabox-default/linearize.pdf"
echo "shared-leaf-mediabox-default/linearize.pdf"

# --- indirect-mediabox-element: a /Page leaf /MediaBox is a direct array with an
# indirect-reference element ([0 0 612 4 0 R]). qpdf 11.9.0's isRectangle()
# dereferences each element via isNumber(), so it is a valid rectangle and is
# kept (NOT defaulted) — repair (3) must resolve each element before defaulting
# (flpdf-nd38, codex review r3522482671). ---
mkdir -p "$REF/indirect-mediabox-element"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/indirect-mediabox-element.pdf" "$REF/indirect-mediabox-element/linearize.pdf"
echo "indirect-mediabox-element/linearize.pdf"

# --- direct-leaf-kid: the root /Pages node's single /Kids entry is a DIRECT
# (inline) /Page dict rather than an indirect reference. qpdf 11.9.0
# getAllPagesInternal mints it into a fresh indirect object via
# makeIndirectObject and rewrites the /Kids entry to the new ref
# (QPDF_pages.cc:113-118) (flpdf-nd38 repair 1). The leaf carries its own valid
# /MediaBox and correct /Type /Page, so only the direct->indirect repair fires.
# qpdf warns ("kid 0 (from 0) is direct; converting to indirect"), so
# --warning-exit-0 keeps the golden reproducible. ---
mkdir -p "$REF/direct-leaf-kid"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/direct-leaf-kid.pdf" "$REF/direct-leaf-kid/linearize.pdf"
echo "direct-leaf-kid/linearize.pdf"

# --- root-pages-points-into-tree: the catalog's /Pages points at the first-page
# LEAF (whose /Parent is the true root) instead of at the true page-tree root.
# qpdf 11.9.0 getAllPages walks the /Parent chain up to the real root and
# rewrites the catalog /Pages (QPDF_pages.cc:50-67) (flpdf-nd38 repair 6). Every
# other aspect is well-formed, so only the root->/Pages correction fires. qpdf
# warns ("document page tree root (root -> /Pages) doesn't point to the root of
# the page tree; attempting to correct"), so --warning-exit-0 keeps the golden
# reproducible. ---
mkdir -p "$REF/root-pages-points-into-tree"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/root-pages-points-into-tree.pdf" "$REF/root-pages-points-into-tree/linearize.pdf"
echo "root-pages-points-into-tree/linearize.pdf"

# --- no-stream-one-page: degenerate catalog/pages/page with no /Contents and no
# /Resources. Pins the DEFLATE-backend hint-stream size delta as the sole
# sanctioned deviation — byte-identical to qpdf under qpdf-zlib-compat (flpdf-05jt). ---
mkdir -p "$REF/no-stream-one-page"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/no-stream-one-page.pdf" "$REF/no-stream-one-page/linearize.pdf"
echo "no-stream-one-page/linearize.pdf"

# --- nonid-id0: linearize (non-16-byte /ID[0] preservation, flpdf-9hc.13.11) ---
mkdir -p "$REF/nonid-id0"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/nonid-id0.pdf" "$REF/nonid-id0/linearize.pdf"
echo "nonid-id0/linearize.pdf"

# Linearized + object streams (cross-reference *stream* path; header floored to
# 1.5). Pins the placeholder-then-patch route (patch_linearized_deterministic_id)
# for a non-16-byte source /ID[0]: qpdf carries the 40-hex id0 verbatim at both
# /ID sites. The byte-identity gate is feature-gated on qpdf-zlib-compat.
qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/nonid-id0.pdf" "$REF/nonid-id0/linearize-objstm.pdf"
echo "nonid-id0/linearize-objstm.pdf"

# --- inherited-resources-one-page: linearize (flpdf-8wo1, direct /Resources on
# an interior /Pages node pushed down to the /Page leaf and minted as a fresh
# indirect object) ---
mkdir -p "$REF/inherited-resources-one-page"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/inherited-resources-one-page.pdf" "$REF/inherited-resources-one-page/linearize.pdf"
echo "inherited-resources-one-page/linearize.pdf"

# --- inherited-rotate-one-page: linearize (flpdf-d8pc, direct SCALAR /Rotate on
# an interior /Pages node copied down to the /Page leaf by value — no new object
# minted, unlike the /Resources dict case above) ---
mkdir -p "$REF/inherited-rotate-one-page"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/inherited-rotate-one-page.pdf" "$REF/inherited-rotate-one-page/linearize.pdf"
echo "inherited-rotate-one-page/linearize.pdf"

# --- missing-trailer-info: dangling /Info 99 0 R dropped, then linearized
# (flpdf-4vpi). Malformed input → qpdf warns, so --warning-exit-0. Pins the
# generate planner's unplanned-ref drop to qpdf's own oracle. ---
mkdir -p "$REF/missing-trailer-info"
qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/missing-trailer-info.pdf" "$REF/missing-trailer-info/linearize-objstm.pdf"
echo "missing-trailer-info/linearize-objstm.pdf"

# --- objstm-lin-split-boundary: missing refs must not inflate the even split
# (flpdf-4vpi / PR #421). qpdf emits one /N 2 ObjStm. ---
mkdir -p "$REF/objstm-lin-split-boundary"
qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/objstm-lin-split-boundary.pdf" "$REF/objstm-lin-split-boundary/linearize-objstm.pdf"
echo "objstm-lin-split-boundary/linearize-objstm.pdf"

# --- dangling-body-one-page: null-resolving body refs (object-0 / missing-xref)
# in the first page AND the Catalog. qpdf drops the null-valued dict keys and
# inlines `null` for the object-0 array element, then linearizes (flpdf-5apf).
# Malformed input → qpdf warns, so --warning-exit-0. ---
mkdir -p "$REF/dangling-body-one-page"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/dangling-body-one-page.pdf" "$REF/dangling-body-one-page/linearize.pdf"
echo "dangling-body-one-page/linearize.pdf"
qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/dangling-body-one-page.pdf" "$REF/dangling-body-one-page/linearize-objstm.pdf"
echo "dangling-body-one-page/linearize-objstm.pdf"

# --- catalog-firstpage-shared-one-page: a Catalog /Ref2 edge to a first-page
# object (the Font) makes it lc_first_page_shared, so qpdf orders the first-page
# section Page, Resources, Content, Font (private before shared) (flpdf-8891). ---
mkdir -p "$REF/catalog-firstpage-shared-one-page"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/catalog-firstpage-shared-one-page.pdf" \
    "$REF/catalog-firstpage-shared-one-page/linearize.pdf"
echo "catalog-firstpage-shared-one-page/linearize.pdf"
qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/catalog-firstpage-shared-one-page.pdf" \
    "$REF/catalog-firstpage-shared-one-page/linearize-objstm.pdf"
echo "catalog-firstpage-shared-one-page/linearize-objstm.pdf"

# --- catalog-firstpage-shared-two-page: cross-page sharing (font 6) and
# document-`others` sharing (font 7 via Catalog /Ref2) coexist in part6's shared
# group (flpdf-8891). Both the classic and the generate-mode multi-page ObjStm
# packing are byte-identical to qpdf; the earlier generate-mode divergence
# (flpdf-9vkl) was resolved by the post-8891 closure-classification fixes and the
# generate golden pins it (it also locks the %PDF-1.4->1.5 version-floor bump qpdf
# applies when emitting object streams). ---
mkdir -p "$REF/catalog-firstpage-shared-two-page"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/catalog-firstpage-shared-two-page.pdf" \
    "$REF/catalog-firstpage-shared-two-page/linearize.pdf"
echo "catalog-firstpage-shared-two-page/linearize.pdf"
qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/catalog-firstpage-shared-two-page.pdf" \
    "$REF/catalog-firstpage-shared-two-page/linearize-objstm.pdf"
echo "catalog-firstpage-shared-two-page/linearize-objstm.pdf"

# --- catalog-otherpage-other-two-page: a page-2-private object (font obj 7) also
# referenced by a Catalog non-OD key (/Ref2) is lc_other (part9), not
# lc_other_page_private (part7), because part7 requires others==0 (flpdf-zda0).
# CLASSIC ONLY (generate sibling: flpdf-pn7h). ---
mkdir -p "$REF/catalog-otherpage-other-two-page"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/catalog-otherpage-other-two-page.pdf" \
    "$REF/catalog-otherpage-other-two-page/linearize.pdf"
echo "catalog-otherpage-other-two-page/linearize.pdf"

# --- catalog-otherpage-other-info-two-page: the catalog-otherpage-other shape
# plus a real /Info dict (obj 10). qpdf orders /Info as a number-sorted member of
# the part9 remaining lc_other set, so the lower-numbered font (obj 7) precedes it
# (font -> new 4, /Info -> new 5). Pins that flpdf no longer promotes /Info to a
# fixed part9-head slot (flpdf-jggp). CLASSIC ONLY. ---
mkdir -p "$REF/catalog-otherpage-other-info-two-page"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/catalog-otherpage-other-info-two-page.pdf" \
    "$REF/catalog-otherpage-other-info-two-page/linearize.pdf"
echo "catalog-otherpage-other-info-two-page/linearize.pdf"

# --- pages-ext-firstpage-shared-one-page: a custom extension key on an interior
# /Pages node references a first-page object, which qpdf keeps (non-inheritable)
# so the object is first-page shared (flpdf-8891). CLASSIC ONLY. ---
mkdir -p "$REF/pages-ext-firstpage-shared-one-page"
qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/pages-ext-firstpage-shared-one-page.pdf" \
    "$REF/pages-ext-firstpage-shared-one-page/linearize.pdf"
echo "pages-ext-firstpage-shared-one-page/linearize.pdf"

# --- resurrect-{free,missing}-one-page: a null-resolving ARRAY ref is resurrected
# as an indirect null body object (flpdf-0gyq). disable -> null body; generate ->
# the null object is the trailing ObjStm member. Malformed -> qpdf warns. ---
for variant in free missing; do
    mkdir -p "$REF/resurrect-$variant-one-page"
    qpdf --linearize --deterministic-id --warning-exit-0 \
        "$FIX/resurrect-$variant-one-page.pdf" "$REF/resurrect-$variant-one-page/linearize.pdf"
    echo "resurrect-$variant-one-page/linearize.pdf"
    qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 \
        "$FIX/resurrect-$variant-one-page.pdf" \
        "$REF/resurrect-$variant-one-page/linearize-objstm.pdf"
    echo "resurrect-$variant-one-page/linearize-objstm.pdf"
done

# NON-linearized --object-streams=generate on the same fixture (flpdf-ndjy): the
# missing /Junk refs must be dropped, not stored as null ObjStm members. qpdf
# emits one /N 4 ObjStm + the xref stream, /Size 7.
qpdf --object-streams=generate --static-id --warning-exit-0 \
    "$FIX/objstm-lin-split-boundary.pdf" "$REF/objstm-lin-split-boundary/generate.pdf"
echo "objstm-lin-split-boundary/generate.pdf"

# --- two-page: plain, static-id, linearize ---
qpdf --deterministic-id --warning-exit-0 \
    "$FIX/two-page.pdf" "$REF/two-page/plain.pdf"
echo "two-page/plain.pdf"

qpdf --static-id --warning-exit-0 \
    "$FIX/two-page.pdf" "$REF/two-page/static-id.pdf"
echo "two-page/static-id.pdf"

qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/two-page.pdf" "$REF/two-page/linearize.pdf"
echo "two-page/linearize.pdf"

# Linearized + object streams (cross-reference *stream* path; header floored to
# 1.5). The byte-identity gate for this output is feature-gated on qpdf-zlib-compat.
qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/two-page.pdf" "$REF/two-page/linearize-objstm.pdf"
echo "two-page/linearize-objstm.pdf"

# --- three-page: plain, static-id, linearize ---
qpdf --deterministic-id --warning-exit-0 \
    "$FIX/three-page.pdf" "$REF/three-page/plain.pdf"
echo "three-page/plain.pdf"

qpdf --static-id --warning-exit-0 \
    "$FIX/three-page.pdf" "$REF/three-page/static-id.pdf"
echo "three-page/static-id.pdf"

qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/three-page.pdf" "$REF/three-page/linearize.pdf"
echo "three-page/linearize.pdf"

# Linearized + object streams (cross-reference *stream* path; header floored to
# 1.5). The byte-identity gate for this output is feature-gated on qpdf-zlib-compat.
qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/three-page.pdf" "$REF/three-page/linearize-objstm.pdf"
echo "three-page/linearize-objstm.pdf"

# Linearized --object-streams=generate with a forced sub-1.5 header: object and
# cross-reference streams are suppressed (PDF 1.5 features under a forced 1.4
# cap), so the output is a CLASSIC linearized PDF at header 1.4 — identical to
# the disable path. Exercises the suppression gate on the linearize writer
# (flpdf-ipc6); feature-gated on qpdf-zlib-compat.
qpdf --linearize --object-streams=generate --force-version=1.4 --deterministic-id --warning-exit-0 \
    "$FIX/three-page.pdf" "$REF/three-page/linearize-objstm-force14.pdf"
echo "three-page/linearize-objstm-force14.pdf"

# --- three-page-objstm: linearize an ObjStm-bearing input (flpdf-zbf9) ---
# qpdf drops the source structural containers; this golden is qpdf's OWN
# linearization of the ObjStm-bearing input (NOT identical to three-page's,
# since qpdf preserves each stream's input dict key order).
mkdir -p "$REF/three-page-objstm"

# Plain Preserve references. The script-level version gate above pins these
# byte-sensitive outputs to qpdf 11.9.0; validate each regenerated file before
# allowing the corpus update to continue.
qpdf --object-streams=preserve --static-id --warning-exit-0 \
    "$FIX/three-page-objstm.pdf" "$REF/three-page-objstm/preserve.pdf"
echo "three-page-objstm/preserve.pdf"
qpdf --check --warning-exit-0 "$REF/three-page-objstm/preserve.pdf"

mkdir -p "$REF/nonmonotonic-objstm-index"
qpdf --object-streams=preserve --static-id --warning-exit-0 \
    "$FIX/nonmonotonic-objstm-index.pdf" "$REF/nonmonotonic-objstm-index/preserve.pdf"
echo "nonmonotonic-objstm-index/preserve.pdf"
qpdf --check --warning-exit-0 "$REF/nonmonotonic-objstm-index/preserve.pdf"

# nonmonotonic-objstm-index-linearizable.pdf: same reversed source-declaration-
# order ObjStm shape as nonmonotonic-objstm-index.pdf, but with a real page so
# --linearize is possible (the base fixture has 0 pages). Probes D-U1
# (docs/qpdf-route-matrix/README.md D-U1 row): qpdf's writeLinearized consumes
# Preserve members in ascending SOURCE OBJECT NUMBER order (the shared
# object_stream_to_objects std::set<QPDFObjGen>, QPDFWriter.cc:2164-2170),
# never the ObjStm's own source-declaration index (QPDF::getObjectStreamData,
# QPDF.cc:2381-2390, never reads getObjStreamIndex()).
mkdir -p "$REF/nonmonotonic-objstm-index-linearizable"
qpdf --linearize --object-streams=preserve --deterministic-id --warning-exit-0 \
    "$FIX/nonmonotonic-objstm-index-linearizable.pdf" \
    "$REF/nonmonotonic-objstm-index-linearizable/linearize-objstm-preserve.pdf"
echo "nonmonotonic-objstm-index-linearizable/linearize-objstm-preserve.pdf"
qpdf --check-linearization \
    "$REF/nonmonotonic-objstm-index-linearizable/linearize-objstm-preserve.pdf"

qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/three-page-objstm.pdf" "$REF/three-page-objstm/linearize-objstm.pdf"
echo "three-page-objstm/linearize-objstm.pdf"

# Forced sub-1.5 header on an ObjStm/xref-stream SOURCE: qpdf keeps the 1.4 header
# and DOWNGRADES the inherited xref stream + ObjStm to a classic table (it does
# not clamp the version up). preserve/disable/generate are byte-identical here, so
# the preserve golden anchors the whole class. Feature-gated on qpdf-zlib-compat
# (flpdf-w35w). Non-linearized (full-rewrite) and linearized counterparts:
qpdf --object-streams=preserve --force-version=1.4 --static-id --warning-exit-0 \
    "$FIX/three-page-objstm.pdf" "$REF/three-page-objstm/downgrade-force14.pdf"
echo "three-page-objstm/downgrade-force14.pdf"
qpdf --linearize --object-streams=preserve --force-version=1.4 --deterministic-id --warning-exit-0 \
    "$FIX/three-page-objstm.pdf" "$REF/three-page-objstm/linearize-downgrade-force14.pdf"
echo "three-page-objstm/linearize-downgrade-force14.pdf"

# NON-linearized --object-streams=preserve on the same ObjStm/xref-stream source,
# with the header left alone: qpdf reuses the source ObjStm membership and keeps
# the inherited cross-reference stream. This anchors the Preserve row of
# cmp_diff_zero_tests' static-id matrix.
qpdf --object-streams=preserve --static-id --warning-exit-0 \
    "$FIX/three-page-objstm.pdf" "$REF/three-page-objstm/preserve.pdf"
echo "three-page-objstm/preserve.pdf"

# NON-linearized --object-streams=generate (cross-reference *stream* form, header
# floored to 1.5). --static-id keeps /ID byte-stable: /ID[0] is the preserved
# source identifier (or the pi constant when the source has none) and /ID[1] is
# the pi constant — both reproducible, so the parity gate is strict (no /ID
# masking). Gated on qpdf-zlib-compat (flpdf-g6hb.1). three-page interleaves
# plain content streams with the ObjStm container; the no-stream fixtures isolate
# the numbering.
qpdf --object-streams=generate --static-id --warning-exit-0 \
    "$FIX/one-page.pdf" "$REF/one-page/generate.pdf"
echo "one-page/generate.pdf"

qpdf --object-streams=generate --static-id --warning-exit-0 \
    "$FIX/two-page.pdf" "$REF/two-page/generate.pdf"
echo "two-page/generate.pdf"

qpdf --object-streams=generate --static-id --warning-exit-0 \
    "$FIX/three-page.pdf" "$REF/three-page/generate.pdf"
echo "three-page/generate.pdf"

qpdf --object-streams=generate --static-id --warning-exit-0 \
    "$FIX/objstm-gen-nostream-5.pdf" "$REF/objstm-gen-nostream-5/generate.pdf"
echo "objstm-gen-nostream-5/generate.pdf"

qpdf --object-streams=generate --static-id --warning-exit-0 \
    "$FIX/objstm-gen-nostream-130rev.pdf" "$REF/objstm-gen-nostream-130rev/generate.pdf"
echo "objstm-gen-nostream-130rev/generate.pdf"

# --object-streams=generate with a forced sub-1.5 header: object streams and
# cross-reference streams are PDF 1.5 features, so qpdf suppresses both under a
# forced version it must not exceed and falls back to a classic xref table while
# keeping the 1.4 header (i.e. generate+force1.4 == disable+force1.4). The parity
# gate for this suppression is feature-gated on qpdf-zlib-compat (flpdf-ipc6).
qpdf --object-streams=generate --force-version=1.4 --static-id --warning-exit-0 \
    "$FIX/three-page.pdf" "$REF/three-page/generate-force14.pdf"
echo "three-page/generate-force14.pdf"

# --- linearized-one-page: plain + re-linearize ---
# Re-linearizing an already-linearized input is NOT redundant: it pins that the
# source's old /Linearized param dict + hint stream are reachability-GC'd rather
# than leaked into the second half (flpdf-phfu).
qpdf --deterministic-id --warning-exit-0 \
    "$FIX/linearized-one-page.pdf" "$REF/linearized-one-page/plain.pdf"
echo "linearized-one-page/plain.pdf"

qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/linearized-one-page.pdf" "$REF/linearized-one-page/linearize.pdf"
echo "linearized-one-page/linearize.pdf"

# --- encrypted-r4-three-page: plain only
# Note: qpdf decrypts using the empty user password by default.
# --deterministic-id is incompatible with encrypted input.
# --decrypt ensures deterministic output; --static-id stabilises the /ID array.
qpdf --decrypt --static-id --warning-exit-0 \
    "$FIX/encrypted-r4-three-page.pdf" "$REF/encrypted-r4-three-page/plain.pdf"
echo "encrypted-r4-three-page/plain.pdf"

# --- encrypted recovered-stream length: qpdf pipes the complete recovered
# ciphertext span before decryption, including the trailing bytes that become
# content-parser tokens. Use the malformed source, not the direct-length
# control fixture, so the oracle covers the recovery path itself.
qpdf --decrypt --linearize --object-streams=disable --stream-data=preserve \
    --deterministic-id --warning-exit-0 \
    "$FIX/encrypted-recovered-eol.pdf" \
    "$REF/encrypted-recovered-eol/linearize-disable.pdf"
qpdf --decrypt --linearize --object-streams=generate --stream-data=preserve \
    --deterministic-id --warning-exit-0 \
    "$FIX/encrypted-recovered-eol.pdf" \
    "$REF/encrypted-recovered-eol/linearize-objstm.pdf"
qpdf --check-linearization \
    "$REF/encrypted-recovered-eol/linearize-disable.pdf"
qpdf --check-linearization \
    "$REF/encrypted-recovered-eol/linearize-objstm.pdf"

# --- later-page object ordering with source ObjStm written out plainly.
# qpdf places the page object itself into part7 before iterating
# obj_user_to_objects[ou_page(i)] (QPDF_linearization.cc:1231-1255), so the page
# dictionary precedes its own descendants even though the map is sorted by
# object id. --object-streams=disable is what exposes the order: under preserve
# these members stay inside the source ObjStm and the sequence is unobservable.
for stem in primary-objstm-exclusive-font untyped-objstm-container; do
    mkdir -p "$REF/$stem"
    qpdf --linearize --object-streams=disable --deterministic-id --warning-exit-0 \
        "$FIX/$stem.pdf" "$REF/$stem/linearize-disable.pdf"
    qpdf --check-linearization "$REF/$stem/linearize-disable.pdf" >/dev/null
    echo "$stem/linearize-disable.pdf"
done

# --- attachment-two-page: plain, static-id ---
qpdf --deterministic-id --warning-exit-0 \
    "$FIX/attachment-two-page.pdf" "$REF/attachment-two-page/plain.pdf"
echo "attachment-two-page/plain.pdf"

qpdf --static-id --warning-exit-0 \
    "$FIX/attachment-two-page.pdf" "$REF/attachment-two-page/static-id.pdf"
echo "attachment-two-page/static-id.pdf"

# --- lone-flate-l9: static-id (plain) + linearize. Both PRESERVE the level-9
#     lone /FlateDecode streams verbatim (qpdf default; no --recompress-flate). ---
qpdf --static-id --warning-exit-0 \
    "$FIX/lone-flate-l9.pdf" "$REF/lone-flate-l9/static-id.pdf"
echo "lone-flate-l9/static-id.pdf"

qpdf --linearize --deterministic-id --warning-exit-0 \
    "$FIX/lone-flate-l9.pdf" "$REF/lone-flate-l9/linearize.pdf"
echo "lone-flate-l9/linearize.pdf"

# --- shared-stream-objstm: linearized + object streams. Page 0 shares an
#     ObjStm-eligible font dict AND an ObjStm-ineligible image stream with
#     page 1; the folded shared-object hint table must list the plain stream
#     before the container in physical object-number order (flpdf-ihb.2). ---
mkdir -p "$REF/shared-stream-objstm"
qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/shared-stream-objstm.pdf" "$REF/shared-stream-objstm/linearize-objstm.pdf"
qpdf --check "$REF/shared-stream-objstm/linearize-objstm.pdf" >/dev/null
echo "shared-stream-objstm/linearize-objstm.pdf"

mkdir -p "$REF/objstm-lin-firstpage-private-before-shared"
qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/objstm-lin-firstpage-private-before-shared.pdf" \
    "$REF/objstm-lin-firstpage-private-before-shared/linearize-objstm.pdf"

# --- objstm-lin-firstpage-private-mint: a non-scalar inherited page attribute
# promoted by optimize is first-page-private. qpdf keeps this plain object
# before the generated first-half ObjStm container (flpdf-25kg.6.20). ---
mkdir -p "$REF/objstm-lin-firstpage-private-mint"
qpdf --linearize --object-streams=generate --static-id --warning-exit-0 \
    "$FIX/objstm-lin-firstpage-private-mint.pdf" \
    "$REF/objstm-lin-firstpage-private-mint/linearize-objstm-static.pdf"

mkdir -p "$REF/objstm-lin-firstpage-private-before-shared-bearing"
qpdf --linearize --object-streams=preserve --deterministic-id --warning-exit-0 \
    "$FIX/objstm-lin-firstpage-private-before-shared-bearing.pdf" \
    "$REF/objstm-lin-firstpage-private-before-shared-bearing/linearize-objstm-preserve.pdf"

qpdf --check-linearization \
    "$REF/objstm-lin-firstpage-private-before-shared/linearize-objstm.pdf"
qpdf --check-linearization \
    "$REF/objstm-lin-firstpage-private-before-shared-bearing/linearize-objstm-preserve.pdf"

mkdir -p "$REF/objstm-lin-otherpage-thumbnail-rest"
qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/objstm-lin-otherpage-thumbnail-rest.pdf" \
    "$REF/objstm-lin-otherpage-thumbnail-rest/linearize-objstm.pdf"

mkdir -p "$REF/objstm-lin-otherpage-thumbnail-rest-bearing"
qpdf --linearize --object-streams=preserve --deterministic-id --warning-exit-0 \
    "$FIX/objstm-lin-otherpage-thumbnail-rest-bearing.pdf" \
    "$REF/objstm-lin-otherpage-thumbnail-rest-bearing/linearize-objstm-preserve.pdf"

qpdf --check-linearization \
    "$REF/objstm-lin-otherpage-thumbnail-rest/linearize-objstm.pdf"
qpdf --check-linearization \
    "$REF/objstm-lin-otherpage-thumbnail-rest-bearing/linearize-objstm-preserve.pdf"

# --- objstm-lin-openaction-preserve-bearing: a qpdf-generated source ObjStm
# carries the Catalog's /OpenAction dictionary while the JavaScript stream it
# references cannot be packed into an ObjStm. qpdf Preserve keeps that source
# container in the first-half part4 region ahead of the plain open-document
# stream, so the combined sequence follows assigned object-number order
# (flpdf-oq7g). ---
mkdir -p "$REF/objstm-lin-openaction-preserve-bearing"
qpdf --linearize --object-streams=preserve --deterministic-id --warning-exit-0 \
    "$FIX/objstm-lin-openaction-preserve-bearing.pdf" \
    "$REF/objstm-lin-openaction-preserve-bearing/linearize-objstm-preserve.pdf"

qpdf --check-linearization \
    "$REF/objstm-lin-openaction-preserve-bearing/linearize-objstm-preserve.pdf"

for stem in objstm-lin-thumb-direct-descendant objstm-lin-thumb-first-edge-wins; do
    mkdir -p "$REF/$stem"
    qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 \
        "$FIX/$stem.pdf" "$REF/$stem/linearize-objstm.pdf"
    qpdf --check-linearization "$REF/$stem/linearize-objstm.pdf"

    bearing="$stem-bearing"
    mkdir -p "$REF/$bearing"
    qpdf --linearize --object-streams=preserve --deterministic-id --warning-exit-0 \
        "$FIX/$bearing.pdf" "$REF/$bearing/linearize-objstm-preserve.pdf"
    qpdf --check-linearization "$REF/$bearing/linearize-objstm-preserve.pdf"
done

mkdir -p \
    "$REF/null-visible-thumb-first-edge" \
    "$REF/null-visible-thumb-first-edge-bearing" \
    "$REF/null-visible-stream-null-length" \
    "$REF/null-length-framing-matrix" \
    "$REF/null-length-framing-matrix-objstm"
qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/null-visible-thumb-first-edge.pdf" \
    "$REF/null-visible-thumb-first-edge/linearize-objstm.pdf"
qpdf --linearize --object-streams=preserve --deterministic-id --warning-exit-0 \
    "$FIX/null-visible-thumb-first-edge-bearing.pdf" \
    "$REF/null-visible-thumb-first-edge-bearing/linearize-objstm-preserve.pdf"
for stream_data in preserve uncompress; do
    qpdf --linearize --object-streams=generate \
        --stream-data="$stream_data" --deterministic-id --warning-exit-0 \
        "$FIX/null-visible-thumb-first-edge.pdf" \
        "$REF/null-visible-thumb-first-edge/linearize-objstm-stream-$stream_data.pdf"
    qpdf --linearize --object-streams=preserve \
        --stream-data="$stream_data" --deterministic-id --warning-exit-0 \
        "$FIX/null-visible-thumb-first-edge-bearing.pdf" \
        "$REF/null-visible-thumb-first-edge-bearing/linearize-objstm-stream-$stream_data.pdf"
done
qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/null-visible-stale-generation.pdf" \
    "$REF/null-visible-stale-generation/linearize-objstm.pdf"
qpdf --linearize --object-streams=disable --stream-data=preserve \
    --deterministic-id --warning-exit-0 \
    "$FIX/null-visible-stream-null-length.pdf" \
    "$REF/null-visible-stream-null-length/linearize-preserve.pdf"
qpdf --linearize --object-streams=preserve --deterministic-id --warning-exit-0 \
    "$FIX/null-visible-preserve-signature.pdf" \
    "$REF/null-visible-preserve-signature/linearize-objstm-preserve.pdf"
qpdf --linearize --object-streams=preserve --deterministic-id --warning-exit-0 \
    "$FIX/null-visible-preserve-signature-null-fields.pdf" \
    "$REF/null-visible-preserve-signature-null-fields/linearize-objstm-preserve.pdf"
for stream_data in preserve uncompress compress; do
    qpdf --object-streams=disable \
        --stream-data="$stream_data" --static-id --warning-exit-0 \
        "$FIX/null-length-framing-matrix.pdf" \
        "$REF/null-length-framing-matrix/plain-$stream_data.pdf"
    qpdf --object-streams=generate \
        --stream-data="$stream_data" --static-id --warning-exit-0 \
        "$FIX/null-length-framing-matrix.pdf" \
        "$REF/null-length-framing-matrix/generate-$stream_data.pdf"
    qpdf --object-streams=preserve \
        --stream-data="$stream_data" --static-id --warning-exit-0 \
        "$FIX/null-length-framing-matrix-objstm.pdf" \
        "$REF/null-length-framing-matrix-objstm/preserve-$stream_data.pdf"
    qpdf --linearize --object-streams=disable \
        --stream-data="$stream_data" --deterministic-id --warning-exit-0 \
        "$FIX/null-length-framing-matrix.pdf" \
        "$REF/null-length-framing-matrix/linearize-$stream_data.pdf"
done
qpdf --check-linearization \
    "$REF/null-visible-thumb-first-edge/linearize-objstm.pdf"
qpdf --check-linearization \
    "$REF/null-visible-thumb-first-edge-bearing/linearize-objstm-preserve.pdf"
for stream_data in preserve uncompress; do
    qpdf --check-linearization \
        "$REF/null-visible-thumb-first-edge/linearize-objstm-stream-$stream_data.pdf"
    qpdf --check-linearization \
        "$REF/null-visible-thumb-first-edge-bearing/linearize-objstm-stream-$stream_data.pdf"
done
qpdf --check-linearization \
    "$REF/null-visible-stale-generation/linearize-objstm.pdf"
qpdf --check-linearization \
    "$REF/null-visible-stream-null-length/linearize-preserve.pdf"
qpdf --check --warning-exit-0 \
    "$REF/null-visible-stream-null-length/linearize-preserve.pdf"
qpdf --check-linearization \
    "$REF/null-visible-preserve-signature/linearize-objstm-preserve.pdf"
qpdf --check-linearization \
    "$REF/null-visible-preserve-signature-null-fields/linearize-objstm-preserve.pdf"
qpdf --check --warning-exit-0 \
    "$REF/null-visible-preserve-signature/linearize-objstm-preserve.pdf"
qpdf --check --warning-exit-0 \
    "$REF/null-visible-preserve-signature-null-fields/linearize-objstm-preserve.pdf"
for stream_data in preserve uncompress compress; do
    qpdf --check --warning-exit-0 \
        "$REF/null-length-framing-matrix/plain-$stream_data.pdf"
    qpdf --check --warning-exit-0 \
        "$REF/null-length-framing-matrix/generate-$stream_data.pdf"
    qpdf --check --warning-exit-0 \
        "$REF/null-length-framing-matrix-objstm/preserve-$stream_data.pdf"
    qpdf --check-linearization \
        "$REF/null-length-framing-matrix/linearize-$stream_data.pdf"
    qpdf --check --warning-exit-0 \
        "$REF/null-length-framing-matrix/linearize-$stream_data.pdf"
done

# Linearized generate-mode >cap goldens (flpdf-g6hb.2). See the fixture block
# above for each scenario. Compared structurally (and strictly where flpdf
# reaches byte-identity) by cmp_linearize_objstm_tests under qpdf-zlib-compat.
for stem in objstm-lin-sharedfonts-100 objstm-lin-cap-boundary-199 \
            objstm-lin-mixed-60-70 \
            objstm-lin-threepage-2-120 objstm-lin-disc-2-250-2 \
            objstm-lin-openaction-80-80 objstm-lin-openaction-multi-od \
            objstm-lin-outlines-80-80 \
            objstm-lin-outlines-80-200 objstm-lin-useoutlines-80-80 \
            objstm-lin-outlines-shared-page-80-80 objstm-lin-outlines-coloc-200-20 \
            objstm-lin-outlines-otherpage-2-60-20 \
            objstm-lin-outlines-otherpage-0-60-20 \
            objstm-lin-outlines-otherpage-2-120-20 \
            objstm-lin-outlines-otherpage-0-120-20 \
            objstm-lin-otherpage-others-48-50 \
            objstm-lin-otherpage-private-250-0 \
            objstm-lin-otherpage-pages-200-100 \
            objstm-lin-outlines-multi-1-250 \
            objstm-lin-part9-categories-74-225 \
            objstm-lin-part9-categories-thumb-74-225 \
            objstm-lin-part9-pages-shared-thumb-74-225 \
            objstm-lin-thumbnail-catalog-other \
            objstm-lin-otherpage-shared-docother \
            objstm-lin-outline-od-shared-stream \
            objstm-lin-useoutline-od-shared-stream \
            objstm-lin-acroform-widget-page0-5-10 \
            objstm-lin-acroform-widget-ap-stream-page0 \
            objstm-lin-acroform-widget-page1-only \
            objstm-lin-acroform-widget-page1-page2 \
            objstm-lin-thumbnail-private-shared \
            objstm-lin-thumb-firstpage-shared \
            objstm-lin-od-indirect-length objstm-lin-od-indirect-length-flate \
            objstm-lin-page-contents-indirect-length \
            objstm-lin-page-contents-indirect-length-flate; do
    mkdir -p "$REF/$stem"
    qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 \
        "$FIX/$stem.pdf" "$REF/$stem/linearize-objstm.pdf"
    qpdf --check "$REF/$stem/linearize-objstm.pdf" >/dev/null
    echo "$stem/linearize-objstm.pdf"
done

# Plain full-rewrite + non-linearized generate goldens for the orphaned-/Length-
# holder drop (flpdf-sqkq). The OD fixtures' indirect /Length holder (obj 7) is
# reachable only via the JS stream's /Length; once /Length is normalized to a
# direct integer it orphans and qpdf garbage-collects it. Pinned byte-identical
# by cmp_diff_zero_tests (static-id) and cmp_generate_objstm_tests (generate)
# under qpdf-zlib-compat.
#
# The preserve.pdf golden (flpdf-3g8o) pins that qpdf drops the holder and
# direct-izes /Length even under --stream-data=preserve (it keeps stream bytes
# verbatim but still normalizes every /Length to a direct integer). Pinned by
# cmp_diff_zero_tests' *_preserve tests under qpdf-zlib-compat.
for stem in objstm-lin-od-indirect-length objstm-lin-od-indirect-length-flate; do
    qpdf --static-id --warning-exit-0 \
        "$FIX/$stem.pdf" "$REF/$stem/static-id.pdf"
    echo "$stem/static-id.pdf"
    qpdf --object-streams=generate --static-id --warning-exit-0 \
        "$FIX/$stem.pdf" "$REF/$stem/generate.pdf"
    echo "$stem/generate.pdf"
    qpdf --stream-data=preserve --static-id --warning-exit-0 \
        "$FIX/$stem.pdf" "$REF/$stem/preserve.pdf"
    echo "$stem/preserve.pdf"
done

# Plain full-rewrite golden for the KEPT indirect-/Length-holder case (flpdf-q1j2),
# the dual of the orphan OD fixtures above. The image XObject (obj 5) is a
# /DCTDecode passthrough (flpdf cannot decode it) carrying an INDIRECT /Length
# (6 0 R) whose holder (obj 6) is ALSO referenced by the catalog (/KeepHolder),
# so it stays live. qpdf direct-izes /Length to the raw byte count while KEEPING
# the holder (it has another live reference). Pinned byte-identical by
# cmp_diff_zero_tests under qpdf-zlib-compat. The flat (static-id) golden pins the
# plain rewrite; the linearized generate golden (linearize-objstm.pdf) pins the
# first-page closure + object-numbering parity (flpdf-hwx0): the image XObject's
# indirect /Length holder must not be page-reachable (qpdf directizes /Length), and
# the first-page section must be ordered by source object number.
#
# The preserve.pdf golden (flpdf-3g8o) pins the same direct-ization under
# --stream-data=preserve: qpdf direct-izes the kept-holder stream's /Length even
# when the bytes are kept verbatim, so flpdf must too (its preserve arm normalizes
# /Length whether or not the holder then orphans). Pinned by cmp_diff_zero_tests'
# kept_indirect_length_preserve_* test under qpdf-zlib-compat.
if [[ ! -f "$FIX/kept-indirect-length.pdf" ]]; then
    echo "Generating kept-indirect-length.pdf ..."
    python3 "$ROOT/docs/plans/tools/gen_kept_indirect_length.py" > "$FIX/kept-indirect-length.pdf"
else
    echo "Skipping kept-indirect-length.pdf (already exists)"
fi
mkdir -p "$REF/kept-indirect-length"
qpdf --static-id --warning-exit-0 \
    "$FIX/kept-indirect-length.pdf" "$REF/kept-indirect-length/static-id.pdf"
echo "kept-indirect-length/static-id.pdf"
qpdf --stream-data=preserve --static-id --warning-exit-0 \
    "$FIX/kept-indirect-length.pdf" "$REF/kept-indirect-length/preserve.pdf"
echo "kept-indirect-length/preserve.pdf"
qpdf --linearize --object-streams=generate --deterministic-id --warning-exit-0 \
    "$FIX/kept-indirect-length.pdf" "$REF/kept-indirect-length/linearize-objstm.pdf"
# --warning-exit-0: obj 5 is a deliberate placeholder DCTDecode stream (see the
# fixture note above — qpdf cannot decode it), so --check emits a stream-decode
# WARNING (exit 3) that would otherwise abort the whole run under `set -e`. The
# flag zeroes warnings only; a real structural error still exits 2 and aborts.
qpdf --check --warning-exit-0 "$REF/kept-indirect-length/linearize-objstm.pdf" >/dev/null
echo "kept-indirect-length/linearize-objstm.pdf"

# Linearized >cap preserve golden for the ObjStm-bearing fixture (flpdf-ihb.4).
# Distinct filename (linearize-objstm-preserve.pdf) so it never collides with the
# generate-mode linearize-objstm.pdf goldens. preserve keeps qpdf's source ObjStm
# grouping (68/67/68) minus the erased /Catalog + /Page dicts => 3 containers
# 66/66/68 in the linearized output.
mkdir -p "$REF/objstm-lin-cap-boundary-199-bearing"
qpdf --linearize --object-streams=preserve --deterministic-id --warning-exit-0 \
    "$FIX/objstm-lin-cap-boundary-199-bearing.pdf" \
    "$REF/objstm-lin-cap-boundary-199-bearing/linearize-objstm-preserve.pdf"
echo "objstm-lin-cap-boundary-199-bearing/linearize-objstm-preserve.pdf"

# Preserve must keep the mixed-user source ObjStm intact and classify the
# container from the union of its member users.
mkdir -p "$REF/objstm-lin-otherpage-shared-docother-bearing"
qpdf --linearize --object-streams=preserve --deterministic-id --warning-exit-0 \
    "$FIX/objstm-lin-otherpage-shared-docother-bearing.pdf" \
    "$REF/objstm-lin-otherpage-shared-docother-bearing/linearize-objstm-preserve.pdf"
echo "objstm-lin-otherpage-shared-docother-bearing/linearize-objstm-preserve.pdf"

# Classic (non-ObjStm) linearize goldens for outline section routing (flpdf-vvjr.2).
# outlines-80-80: outlines route to part9 (second-half, !UseOutlines).
# useoutlines-80-80: outlines route to part6 (first-page section, UseOutlines).
# outlines-shared-page-80-80 (flpdf-q2zw): one font is referenced by BOTH pages
#   AND an outline item (/Extra), so qpdf's in_outlines category outranks
#   in_first_page and that font lands in part9 (second half) — pins the classic
#   path's outline > first-page precedence (the ObjStm path already covered it).
# useoutlines-shared-page-80-80 (flpdf-sft9): the same page∩outline overlap
#   under /PageMode /UseOutlines; the overlapping font stays in part6 and must
#   remain present in page 1's shared-object identifiers.
# Pinned to linearize-classic.pdf to coexist with the ObjStm golden in the same dir.
for stem in objstm-lin-outlines-80-80 objstm-lin-useoutlines-80-80 \
    objstm-lin-outlines-shared-page-80-80 objstm-lin-useoutlines-shared-page-80-80; do
    mkdir -p "$REF/$stem"
    qpdf --linearize --deterministic-id --warning-exit-0 \
        "$FIX/$stem.pdf" "$REF/$stem/linearize-classic.pdf"
    qpdf --check "$REF/$stem/linearize-classic.pdf" >/dev/null
    echo "$stem/linearize-classic.pdf"
done

# Open-document closure fixtures (flpdf-lubb). qpdf routes objects reachable from the
# catalog open-document keys (/OpenAction, /AcroForm, /PageMode, /Threads,
# /ViewerPreferences) and trailer /Encrypt into part4 (first half, before /O),
# independent of object-stream mode (QPDF_linearization.cc:1118-1182). These fixtures
# carry no source ObjStm, so `qpdf --linearize` (default) == `--object-streams=disable`;
# the classic golden pins preserve/disable-mode byte parity for the open-document
# partition. (The generate-mode goldens live alongside as linearize-objstm.pdf.)
for stem in objstm-lin-od-indirect-length objstm-lin-od-indirect-length-flate \
    objstm-lin-openaction-80-80 objstm-lin-openaction-multi-od \
    objstm-lin-acroform-widget-page1-page2 objstm-lin-acroform-widget-page1-only \
    objstm-lin-acroform-widget-page0-5-10 objstm-lin-acroform-widget-ap-stream-page0 \
    objstm-lin-useoutline-od-shared-stream objstm-lin-outline-od-shared-stream; do
    mkdir -p "$REF/$stem"
    qpdf --linearize --deterministic-id --warning-exit-0 \
        "$FIX/$stem.pdf" "$REF/$stem/linearize-classic.pdf"
    qpdf --check "$REF/$stem/linearize-classic.pdf" >/dev/null
    echo "$stem/linearize-classic.pdf"
done

# --- flpdf-d3eo9: signed AcroForm values stay plain in the open-document part ---
# qpdf excludes signed value dictionaries from ObjStm membership, but their
# /AcroForm object-user classification still places them before /O. Keep the
# linearized Generate goldens beside the source fixtures so the library byte
# gate covers every signature graph shape in the issue.
for stem in acroform-sig-field-only acroform-sig-widget \
            acroform-sig-nonterminal-parent acroform-sig-nonannotation-terminal \
            acroform-sig-parent-pure-widget-kid acroform-sig-dss-shared \
            acroform-sig-indirect-fields; do
    mkdir -p "$REF/$stem"
    qpdf --linearize --object-streams=generate --stream-data=uncompress \
        --deterministic-id --warning-exit-0 \
        "$FIX/$stem.pdf" "$REF/$stem/linearize-objstm.pdf"
    qpdf --check-linearization "$REF/$stem/linearize-objstm.pdf"
    echo "$stem/linearize-objstm.pdf"
done

# --- hn1g.15: qpdf --remove-restrictions == disableDigitalSignatures oracle ---
for stem in perms-docmdp-one-page acroform-sig-field-only acroform-sig-widget \
            acroform-sig-nonterminal-parent acroform-sig-nonannotation-terminal \
            acroform-sig-orphan-widget acroform-sig-unsigned-placeholder \
            acroform-sig-parent-pure-widget-kid \
            acroform-sig-dss-shared acroform-sig-indirect-fields; do
    mkdir -p "$REF/$stem"
    qpdf --remove-restrictions --static-id --warning-exit-0 \
        "$FIX/$stem.pdf" "$REF/$stem/remove-restrictions.pdf"
    echo "$stem/remove-restrictions.pdf"
done

# --- flpdf-9hc.16.15: qpdf oracle for /Extensions /ADBE removal branches ---
for stem in one-page-stale-adbe-no-ext one-page-stale-adbe-no-ext-vendor; do
    mkdir -p "$REF/$stem"
    qpdf --static-id --newline-before-endstream=no --warning-exit-0 \
        "$FIX/$stem.pdf" "$REF/$stem/adbe-strip.pdf"
    echo "$stem/adbe-strip.pdf"
done

# --- flpdf-9hc.16.16: qpdf oracle for /Extensions /ADBE injection branches ---
for stem in one-page-no-ext one-page-xyzw-only one-page-ext-indirect; do
    mkdir -p "$REF/$stem"
    qpdf --min-version=1.7.8 --static-id --warning-exit-0 \
        "$FIX/$stem.pdf" "$REF/$stem/adbe-inject.pdf"
    echo "$stem/adbe-inject.pdf"
done

# --- Generate object-stream membership is fixed in QPDFWriter::doWriteSetup
# (QPDFWriter.cc:2125-2139), before write() calls prepareFileForWrite
# (QPDFWriter.cc:2195) and directizes an indirect Catalog /Extensions
# dictionary. Both fixtures below carry such a dictionary, so the object is
# still an ObjStm member in qpdf's output even though preparation inlines the
# Catalog reference afterwards. Encryption is what makes these routes distinct
# from the plain --object-streams=generate goldens above. RC4-128 keeps the
# bytes reproducible (AES would add a random IV per stream), and both option
# sets suppress stream compression (--qdf implies it; --normalize-content=y
# needs --compress-streams=n) so the goldens do not depend on the DEFLATE
# backend. ---
for stem in one-page-ext-indirect linearize-indirect-extensions; do
    mkdir -p "$REF/$stem"
    qpdf --allow-weak-crypto --encrypt u o 128 -- \
        --qdf --object-streams=generate --static-id --warning-exit-0 \
        "$FIX/$stem.pdf" "$REF/$stem/encrypt-qdf-generate.pdf"
    echo "$stem/encrypt-qdf-generate.pdf"
    qpdf --allow-weak-crypto --encrypt u o 128 -- \
        --normalize-content=y --compress-streams=n --object-streams=generate \
        --static-id --warning-exit-0 \
        "$FIX/$stem.pdf" "$REF/$stem/encrypt-normalize-generate.pdf"
    echo "$stem/encrypt-normalize-generate.pdf"
done

# The same route without encryption is reached through a non-empty
# QPDFWriter::setExtraHeaderText (QPDFWriter.cc:269), which has no QPDFJob or
# command-line binding, so this golden comes from the qpdf C++ API. The
# generator's own self-check proves the API configuration reproduces
# `qpdf --qdf --object-streams=generate --static-id` when the header is empty.
"$ROOT/scripts/generate-qpdf-extra-header-golden.sh" \
    "$FIX/one-page-ext-indirect.pdf" \
    "$REF/one-page-ext-indirect/extra-header-qdf-generate.pdf" \
    '%% flpdf extra header
'
echo "one-page-ext-indirect/extra-header-qdf-generate.pdf"

# AES-128 (V=4/AESV2) encrypted output. --static-id pins /ID and
# --static-aes-iv pins the AES initialization vector, so the bytes are
# reproducible; without both, qpdf draws them randomly and the golden would
# differ on every run. Consumed by
# crates/flpdf-cli/tests/encrypt_cli_tests.rs::encrypted_document_is_byte_identical_to_qpdf.
qpdf --static-id --static-aes-iv \
    --encrypt "" "" 128 --use-aes=y -- \
    "$FIX/one-page.pdf" \
    "$REF/encrypted-document-is-byte-identical-to-qpdf.pdf"
echo "encrypted-document-is-byte-identical-to-qpdf.pdf"

echo ""
echo "=== All references generated ==="

# ---------------------------------------------------------------------------
# Phase 2b: Overlay / underlay reference outputs (epic flpdf-9hc.16)
# ---------------------------------------------------------------------------

mkdir -p "$REF/overlay"

# Simplest overlay: 1-page source onto page 1 of a 3-page dest (identity cm,
# same MediaBox). --static-id pins the trailer /ID. Source exhausts after page 1
# (no --repeat) so pages 2-3 are untouched. This is the .16.3 byte-identity gate.
qpdf --static-id --warning-exit-0 \
    "$FIX/three-page.pdf" --overlay "$FIX/one-page.pdf" -- \
    "$REF/overlay/three-page-overlay-one-page.pdf"
echo "overlay/three-page-overlay-one-page.pdf"

# Page-range mapping variants (epic flpdf-9hc.16.4):
#  - default: 2-page source onto 3-page dest -> p1<-s1, p2<-s2, p3 untouched.
#  - --repeat=1: 1-page source repeated onto all 3 dest pages.
#  - --to=2-3: 2-page source paired with dest pages 2,3 (p1 untouched).
qpdf --static-id --warning-exit-0 \
    "$FIX/three-page.pdf" --overlay "$FIX/two-page.pdf" -- \
    "$REF/overlay/three-page-overlay-two-page.pdf"
echo "overlay/three-page-overlay-two-page.pdf"

qpdf --static-id --warning-exit-0 \
    "$FIX/three-page.pdf" --overlay "$FIX/one-page.pdf" --repeat=1 -- \
    "$REF/overlay/three-page-overlay-one-page-repeat1.pdf"
echo "overlay/three-page-overlay-one-page-repeat1.pdf"

qpdf --static-id --warning-exit-0 \
    "$FIX/three-page.pdf" --overlay "$FIX/two-page.pdf" --to=2-3 -- \
    "$REF/overlay/three-page-overlay-two-page-to2-3.pdf"
echo "overlay/three-page-overlay-two-page-to2-3.pdf"

# Multi-spec composition (epic flpdf-9hc.16.5):
#  - two --overlay flags compose left-to-right (both onto the same pages).
#  - --overlay + --underlay: underlay below, overlay above, page in the middle.
qpdf --static-id --warning-exit-0 \
    "$FIX/three-page.pdf" --overlay "$FIX/one-page.pdf" -- \
    --overlay "$FIX/two-page.pdf" -- \
    "$REF/overlay/three-page-two-overlays.pdf"
echo "overlay/three-page-two-overlays.pdf"

qpdf --static-id --warning-exit-0 \
    "$FIX/three-page.pdf" --overlay "$FIX/one-page.pdf" -- \
    --underlay "$FIX/two-page.pdf" -- \
    "$REF/overlay/three-page-overlay-and-underlay.pdf"
echo "overlay/three-page-overlay-and-underlay.pdf"

# Matrix coverage (epic flpdf-9hc.16.7): --from range, pure --underlay, rotated
# source (matrix-transformed placement), and --to + --repeat together.
qpdf --static-id --warning-exit-0 \
    "$FIX/three-page.pdf" --overlay "$FIX/two-page.pdf" --from=2 -- \
    "$REF/overlay/three-page-overlay-two-page-from2.pdf"
echo "overlay/three-page-overlay-two-page-from2.pdf"

# Explicit empty --from= (distinct from an absent --from): qpdf treats it as an
# empty source set, so --repeat cycles from the first dest page. Here from={},
# repeat={2} -> every dest page receives source page 2 (NOT s1,s2 then exhausted).
qpdf --static-id --warning-exit-0 \
    "$FIX/three-page.pdf" --overlay "$FIX/two-page.pdf" --from= --repeat=2 -- \
    "$REF/overlay/three-page-overlay-two-page-from-empty-repeat2.pdf"
echo "overlay/three-page-overlay-two-page-from-empty-repeat2.pdf"

qpdf --static-id --warning-exit-0 \
    "$FIX/three-page.pdf" --underlay "$FIX/two-page.pdf" -- \
    "$REF/overlay/three-page-underlay-two-page.pdf"
echo "overlay/three-page-underlay-two-page.pdf"

qpdf --static-id --warning-exit-0 \
    "$FIX/three-page.pdf" --overlay "$FIX/one-page-r90.pdf" -- \
    "$REF/overlay/three-page-overlay-rotated.pdf"
echo "overlay/three-page-overlay-rotated.pdf"

qpdf --static-id --warning-exit-0 \
    "$FIX/three-page.pdf" --overlay "$FIX/one-page.pdf" --to=1-3 --repeat=1 -- \
    "$REF/overlay/three-page-overlay-to-repeat.pdf"
echo "overlay/three-page-overlay-to-repeat.pdf"

# Byte-parity widening (flpdf-9hc.16.10):
#  - multi-stream source: no /Rotate -> imported Form XObject OMITS /Matrix, and
#    its two content streams coalesce with a single '\n' (gaps 1 + 2).
#  - rotated dest: the dest inverse transform folds into BOTH the /Fx0 and source
#    placement cm (gap 3).
#  - /UserUnit source: the imported Form /Matrix folds the unit scale in (gap 4).
qpdf --static-id --warning-exit-0 \
    "$FIX/three-page.pdf" --overlay "$FIX/multi-stream-one-page.pdf" -- \
    "$REF/overlay/three-page-overlay-multi-stream.pdf"
echo "overlay/three-page-overlay-multi-stream.pdf"

qpdf --static-id --warning-exit-0 \
    "$FIX/one-page-r90.pdf" --overlay "$FIX/one-page.pdf" -- \
    "$REF/overlay/r90-dest-overlay-one-page.pdf"
echo "overlay/r90-dest-overlay-one-page.pdf"

qpdf --static-id --warning-exit-0 \
    "$FIX/three-page.pdf" --overlay "$FIX/userunit-one-page.pdf" -- \
    "$REF/overlay/three-page-overlay-userunit.pdf"
echo "overlay/three-page-overlay-userunit.pdf"

# Swapped-box parity (flpdf-lkk7): a reversed page box must place like its
# normalized form (qpdf getArrayAsRectangle).
#  - swapped dest, plain source: the placement rect normalizes (Edit C).
#  - swapped+/Rotate dest AND source (overlaid onto itself): the dest inverse
#    tmatrix dims (Edit B) and the source Form /Matrix dims (Edit A) normalize too.
qpdf --static-id --warning-exit-0 \
    "$FIX/swapped-box-one-page.pdf" --overlay "$FIX/one-page.pdf" -- \
    "$REF/overlay/swapped-box-overlay-one-page.pdf"
echo "overlay/swapped-box-overlay-one-page.pdf"

qpdf --static-id --warning-exit-0 \
    "$FIX/swapped-box-r90-one-page.pdf" --overlay "$FIX/swapped-box-r90-one-page.pdf" -- \
    "$REF/overlay/swapped-box-r90-overlay-self.pdf"
echo "overlay/swapped-box-r90-overlay-self.pdf"

# ---------------------------------------------------------------------------
# Phase 2b': QDF variants (flpdf-9hc.16.13)
#
# 3 representative overlay scenarios re-encoded with --qdf + --no-original-object-ids
# to cover the QDF writer path (uncompressed streams, object-number relaying, xref
# table form) in combination with overlay/underlay. Goldens serve as regression
# catchers for library-layer QDF+NoOID+overlay parity; uo-1..uo-8 exact byte
# parity is covered separately in flpdf-qtest (Artistic 2.0 isolation).
# ---------------------------------------------------------------------------

# QDF: three-page dest + one-page overlay (smallest QDF+overlay scenario).
qpdf --static-id --qdf --no-original-object-ids --warning-exit-0 \
    "$FIX/three-page.pdf" --overlay "$FIX/one-page.pdf" -- \
    "$REF/overlay/three-page-overlay-one-page-qdf.pdf"
echo "overlay/three-page-overlay-one-page-qdf.pdf"

# QDF: a destination page with an existing annotation retains that annotation
# while a content-only overlay installs /Fx0 and /Fx1.
qpdf --static-id --qdf --no-original-object-ids --warning-exit-0 \
    "$FIX/link-annot-no-acroform.pdf" --overlay "$FIX/one-page.pdf" --to=1 -- \
    "$REF/overlay/overlay-destination-existing-annotation.pdf"
echo "overlay/overlay-destination-existing-annotation.pdf"

# ---- copy-annotations family -----------------------------------------------
#
# These back the `job::overlay::byte_gate` copy-annotations tests. Every one
# repeats a form-bearing source across the 16-page fxo-red destination (or a
# variant of it), so the +N rename path in qpdf's `addAndRenameFormFields`
# (`QPDFAcroFormDocumentHelper.cc:105-108`) fires from placement 2 onward.

# QDF: qtest copy-annotations.test lines 19-28. Source has 5 widget annots over
# 3 top-level fields including a radio group; dest has no /AcroForm.
qpdf --static-id --qdf --no-original-object-ids --warning-exit-0 \
    "$FIX/fxo-red.pdf" --overlay "$FIX/form-fields-and-annotations.pdf" --repeat=1 -- \
    "$REF/overlay/overlay-copy-annotations.pdf"
echo "overlay/overlay-copy-annotations.pdf"

# QDF: two --overlay specs from the same source onto one destination page. This
# is what separates per-placement from per-page finalization: the second
# placement's fields rename to "Text Box 1+1" because the trailing addFormField
# walk refreshed the qualified-name cache between placements.
qpdf --static-id --qdf --no-original-object-ids --warning-exit-0 \
    "$FIX/fxo-red.pdf" --overlay "$FIX/form-fields-and-annotations.pdf" --to=1 -- \
    --overlay "$FIX/form-fields-and-annotations.pdf" --to=1 -- \
    "$REF/overlay/overlay-copy-annotations-two-specs-same-page.pdf"
echo "overlay/overlay-copy-annotations-two-specs-same-page.pdf"

# QDF: source annots carry /P back-references and an inline image.
qpdf --static-id --qdf --no-original-object-ids --warning-exit-0 \
    "$FIX/fxo-red.pdf" --overlay "$FIX/form-fields-and-annotations-p-and-inline.pdf" --repeat=1 -- \
    "$REF/overlay/overlay-source-p-and-inline.pdf"
echo "overlay/overlay-source-p-and-inline.pdf"

# QDF: source has annotations but no /AcroForm, so copyAnnotations runs without
# any field renaming.
qpdf --static-id --qdf --no-original-object-ids --warning-exit-0 \
    "$FIX/fxo-red.pdf" --overlay "$FIX/link-annot-no-acroform.pdf" --repeat=1 -- \
    "$REF/overlay/overlay-link-annot-no-acroform.pdf"
echo "overlay/overlay-link-annot-no-acroform.pdf"

# QDF: destination /AcroForm/Fields is an indirect reference rather than a
# direct array, so the append updates the array object in place.
qpdf --static-id --qdf --no-original-object-ids --warning-exit-0 \
    "$FIX/fxo-red-indirect-fields.pdf" --overlay "$FIX/form-fields-and-annotations.pdf" --repeat=1 -- \
    "$REF/overlay/overlay-onto-indirect-fields.pdf"
echo "overlay/overlay-onto-indirect-fields.pdf"

# QDF: source /AcroForm/DR is a direct dictionary.
qpdf --static-id --qdf --no-original-object-ids --warning-exit-0 \
    "$FIX/fxo-red.pdf" --overlay "$FIX/form-fields-and-annotations-direct-dr.pdf" --repeat=1 -- \
    "$REF/overlay/overlay-source-direct-dr.pdf"
echo "overlay/overlay-source-direct-dr.pdf"

# QDF: destination already has an /AcroForm, so the copied fields merge into it.
qpdf --static-id --qdf --no-original-object-ids --warning-exit-0 \
    "$FIX/fxo-red-with-existing-acroform.pdf" --overlay "$FIX/form-fields-and-annotations.pdf" --repeat=1 -- \
    "$REF/overlay/overlay-onto-existing-acroform.pdf"
echo "overlay/overlay-onto-existing-acroform.pdf"

# QDF: destination /AcroForm already has a /DR whose /Font names collide with
# the source's, so the merge mints /F1_1 and rewrites every copied /DA and
# appearance stream to match.
qpdf --static-id --qdf --no-original-object-ids --warning-exit-0 \
    "$FIX/fxo-red-with-existing-acroform-dr.pdf" --overlay "$FIX/form-fields-and-annotations.pdf" --repeat=1 -- \
    "$REF/overlay/overlay-onto-existing-acroform-dr.pdf"
echo "overlay/overlay-onto-existing-acroform-dr.pdf"

# QDF: same page carries both overlay + underlay (order-preservation test).
qpdf --static-id --qdf --no-original-object-ids --warning-exit-0 \
    "$FIX/three-page.pdf" --overlay "$FIX/one-page.pdf" -- \
    --underlay "$FIX/two-page.pdf" -- \
    "$REF/overlay/three-page-overlay-and-underlay-qdf.pdf"
echo "overlay/three-page-overlay-and-underlay-qdf.pdf"

# QDF: two --overlay flags compose left-to-right (Fx0/Fx1 declaration order).
qpdf --static-id --qdf --no-original-object-ids --warning-exit-0 \
    "$FIX/three-page.pdf" --overlay "$FIX/one-page.pdf" -- \
    --overlay "$FIX/two-page.pdf" -- \
    "$REF/overlay/three-page-two-overlays-qdf.pdf"
echo "overlay/three-page-two-overlays-qdf.pdf"

# --- qdf-contents-ref-array: /Contents is an indirect reference to an Array
# whose two elements are content-stream references. qpdf marks only the two
# streams with `%% Contents for page 1`; the intermediate Array stays unmarked
# (flpdf-10de). ---
qpdf --static-id --qdf --warning-exit-0 \
    "$FIX/qdf-contents-ref-array.pdf" \
    "$REF/qdf-contents-ref-array/qdf-static-id.pdf"
echo "qdf-contents-ref-array/qdf-static-id.pdf"

# --- qdf-ignore-newline: a one-byte metadata stream whose payload does not
# end in LF. qpdf adds stream framing, emits `%QDF: ignore_newline`, and keeps
# the indirect length holder at the raw payload length (flpdf-tzgk). ---
mkdir -p "$REF/qdf-ignore-newline"
qpdf --static-id --qdf --warning-exit-0 \
    "$FIX/qdf-ignore-newline.pdf" \
    "$REF/qdf-ignore-newline/qdf-static-id.pdf"
echo "qdf-ignore-newline/qdf-static-id.pdf"

# --- multi-contents-one-page: QDF coalesce-contents conditional separator
# The first decoded content stream already ends in LF. qpdf's
# pipeContentStreams must not add a second LF before the following stream.
mkdir -p "$REF/multi-contents-one-page"
qpdf --qdf --coalesce-contents --static-id --warning-exit-0 \
    "$FIX/multi-contents-one-page.pdf" \
    "$REF/multi-contents-one-page/coalesce-qdf.pdf"
echo "multi-contents-one-page/coalesce-qdf.pdf"


echo ""

# ---------------------------------------------------------------------------
# Phase 3: Size check (fail if any reference exceeds 100 KB)
# ---------------------------------------------------------------------------

echo ""
echo "=== Size check (limit: 100 KB per file) ==="
LIMIT=$((100 * 1024))
FAILED=0
# Portable file size: GNU stat uses -c%s, BSD/macOS stat uses -f%z.
file_size() {
    if size=$(stat -c%s "$1" 2>/dev/null); then
        printf '%s' "$size"
    else
        stat -f%z "$1"
    fi
}
while IFS= read -r -d '' f; do
    size=$(file_size "$f")
    rel="${f#"$ROOT"/}"
    if [[ "$size" -gt "$LIMIT" ]]; then
        echo "OVER LIMIT: $rel ($size bytes)"
        FAILED=1
    else
        echo "OK: $rel ($size bytes)"
    fi
done < <(find "$REF" -name "*.pdf" -print0 | sort -z)

if [[ "$FAILED" -eq 1 ]]; then
    echo ""
    echo "ERROR: One or more reference files exceed 100 KB limit." >&2
    exit 1
fi

echo ""
echo "Done."
