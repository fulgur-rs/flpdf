#!/usr/bin/env python3
"""Keep the non-resolving `ObjectHandle::peek_*` readers inside the object layer.

qpdf's `QPDFObjectHandle` accessors (`isNull`, `getIntValue`, `getDictAsMap`
and the rest) dereference an indirect handle before they look at it. Only
qpdf's object layer itself (the parser, the object cache and resolver, and
xref reconstruction) inspects the underlying `QPDFObject` without resolving
it. flpdf's `peek_*` methods are that raw read, so production code outside
the object layer must use the public resolving accessors instead.

`--check` exits non-zero and lists every `peek_*` call in a production file
that is not on the allowlist. Test files (`tests/`, `*_tests.rs`,
`*_test.rs`) are exempt: they may assert on a handle's state without
resolving it.
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# Files that port qpdf object-layer code, which reads `QPDFObject` directly.
ALLOWED = frozenset(
    {
        # The handle type itself: `peek_*` back the resolving accessors.
        "crates/flpdf/src/object_handle.rs",
        # QPDFParser (`QPDFParser.cc`), e.g. `fixMissingKeys`.
        "crates/flpdf/src/parser.rs",
        # QPDF object cache and resolution (`QPDF.cc`, `QPDF_objects.cc`).
        "crates/flpdf/src/reader.rs",
        "crates/flpdf/src/reader/resolver.rs",
        # xref reading and reconstruction, which reads raw trailer slots
        # (`QPDF::read_xref`, `QPDF::reconstruct_xref`).
        "crates/flpdf/src/xref.rs",
    }
)

CALL = re.compile(r"\.peek_(?:as_[a-z]+|is_null)\(")


def is_test_file(rel: str) -> bool:
    name = rel.rsplit("/", 1)[-1]
    return "/tests/" in rel or name.endswith("_tests.rs") or name.endswith("_test.rs")


def find_violations(root: Path) -> list[str]:
    violations = []
    for path in sorted((root / "crates").rglob("*.rs")):
        rel = path.relative_to(root).as_posix()
        if rel in ALLOWED or is_test_file(rel):
            continue
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            if CALL.search(line):
                violations.append(f"{rel}:{number}: {line.strip()}")
    return violations


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="fail on violations")
    parser.add_argument("--root", type=Path, default=ROOT)
    args = parser.parse_args(argv)

    violations = find_violations(args.root)
    for violation in violations:
        print(violation)
    if violations:
        print(
            f"check-peek-callers: {len(violations)} non-resolving peek_* call(s) "
            "outside the object layer; use the resolving accessor (as_*/is_null)",
            file=sys.stderr,
        )
        return 1 if args.check else 0
    print("check-peek-callers: OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
