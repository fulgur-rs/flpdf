#!/usr/bin/env python3
"""Keep the ⚪ deviation candidates and their approval state machine-readable.

docs/qpdf-deviation-registry.toml lists every qpdf deviation candidate with
an approval status. docs/qpdf-correspondence.md writes each ⚪ as

    ⚪<status> `dev:<id>`

with <status> one of `?` (pending), `✔` (approved), `✘` (rejected). This
checker enforces:

- every registry entry is well formed, ids are unique slugs, and an
  approved entry names at least one byte gate that exists in the tree;
- every ⚪ in the correspondence doc carries a status mark and a `dev:` tag
  whose status matches the registry, except on lines marked
  `<!-- deviation-prose -->` (legend, totals and prose that talk about ⚪
  as a category);
- every registry entry is referenced from the doc at least once.

Usage:
    scripts/check-qpdf-deviation-registry.py --check
    scripts/check-qpdf-deviation-registry.py --summary   # counts per status
"""

from __future__ import annotations

import argparse
import re
import sys
import tomllib
from collections import Counter
from dataclasses import dataclass
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
REGISTRY = REPO / "docs" / "qpdf-deviation-registry.toml"
CORRESPONDENCE = REPO / "docs" / "qpdf-correspondence.md"

CLASSES = frozenset({"A", "B", "C"})
STATUS_MARKS = {"pending": "?", "approved": "✔", "rejected": "✘"}
FIELDS = frozenset({"id", "title", "class", "status", "locations", "gate", "decision"})
REQUIRED = ("id", "title", "class", "status", "locations", "gate")
PROSE_MARKER = "<!-- deviation-prose -->"

_ID_RE = re.compile(r"^[a-z0-9]+(?:-[a-z0-9]+)*$")
_GATE_RE = re.compile(r"^(?P<path>[^:\s]+)::(?P<test>[A-Za-z_][A-Za-z0-9_]*)$")
_TAGGED_RE = re.compile(r"⚪(?P<mark>[?✔✘]) `dev:(?P<id>[^`]+)`")


@dataclass(frozen=True)
class Deviation:
    id: str
    status: str


def load_registry(text: str, repo: Path) -> tuple[dict[str, Deviation], list[str]]:
    errors: list[str] = []
    try:
        data = tomllib.loads(text)
    except tomllib.TOMLDecodeError as exc:
        return {}, [f"registry: invalid TOML: {exc}"]
    unknown_top = set(data) - {"deviation"}
    if unknown_top:
        errors.append(f"registry: unknown top-level keys {sorted(unknown_top)}")
    entries = data.get("deviation", [])
    if not isinstance(entries, list) or not entries:
        return {}, errors + ["registry: no [[deviation]] entries"]

    registry: dict[str, Deviation] = {}
    for index, entry in enumerate(entries, 1):
        where = f"registry entry {index}"
        missing = [field for field in REQUIRED if field not in entry]
        if missing:
            errors.append(f"{where}: missing {', '.join(missing)}")
            continue
        extra = set(entry) - FIELDS
        if extra:
            errors.append(f"{where}: unknown fields {sorted(extra)}")
        ident = entry["id"]
        if not isinstance(ident, str) or not _ID_RE.fullmatch(ident):
            errors.append(f"{where}: id {ident!r} must be a lowercase slug")
            continue
        where = f"registry {ident}"
        if ident in registry:
            errors.append(f"{where}: duplicate id")
            continue
        if not isinstance(entry["title"], str) or not entry["title"].strip():
            errors.append(f"{where}: title must be a non-empty string")
        if entry["class"] not in CLASSES:
            errors.append(f"{where}: class must be one of A, B, C")
        status = entry["status"]
        if status not in STATUS_MARKS:
            errors.append(f"{where}: status must be pending, approved or rejected")
            continue
        for field in ("locations", "gate"):
            value = entry[field]
            if not isinstance(value, list) or not all(
                isinstance(item, str) and item.strip() for item in value
            ):
                errors.append(f"{where}: {field} must be a list of strings")
        if not entry["locations"]:
            errors.append(f"{where}: locations must not be empty")
        decision = entry.get("decision")
        if status != "pending" and not (isinstance(decision, str) and decision.strip()):
            errors.append(f"{where}: {status} entry requires decision")
        if status == "approved" and not entry["gate"]:
            errors.append(f"{where}: approved entry requires at least one gate test")
        for gate in entry["gate"] if isinstance(entry["gate"], list) else []:
            match = _GATE_RE.fullmatch(gate) if isinstance(gate, str) else None
            if match is None:
                errors.append(f"{where}: gate {gate!r} must be <path>::<test>")
                continue
            path = repo / match["path"]
            if not path.is_file():
                errors.append(f"{where}: gate file {match['path']} does not exist")
            elif not re.search(
                rf"\bfn\s+{re.escape(match['test'])}\b",
                path.read_text(encoding="utf-8"),
            ):
                errors.append(
                    f"{where}: gate test {match['test']} not found in {match['path']}"
                )
        registry[ident] = Deviation(id=ident, status=status)
    return registry, errors


def check_document(
    text: str, registry: dict[str, Deviation]
) -> tuple[Counter[str], list[str]]:
    errors: list[str] = []
    references: Counter[str] = Counter()
    for lineno, line in enumerate(text.splitlines(), 1):
        if "⚪" not in line or PROSE_MARKER in line:
            continue
        tagged = list(_TAGGED_RE.finditer(line))
        if line.count("⚪") != len(tagged):
            errors.append(
                f"correspondence:{lineno}: every ⚪ must be written as "
                "⚪<?|✔|✘> `dev:<id>`"
            )
        for match in tagged:
            ident = match["id"]
            entry = registry.get(ident)
            if entry is None:
                errors.append(f"correspondence:{lineno}: unknown deviation id {ident!r}")
                continue
            references[ident] += 1
            expected = STATUS_MARKS[entry.status]
            if match["mark"] != expected:
                errors.append(
                    f"correspondence:{lineno}: dev:{ident} is {entry.status} in "
                    f"the registry and must be marked ⚪{expected}"
                )
    for ident in sorted(set(registry) - set(references)):
        errors.append(f"registry {ident}: not referenced from qpdf-correspondence.md")
    return references, errors


def run(registry_path: Path, doc_path: Path, repo: Path) -> tuple[dict[str, Deviation], list[str]]:
    registry, errors = load_registry(registry_path.read_text(encoding="utf-8"), repo)
    if registry:
        _, doc_errors = check_document(doc_path.read_text(encoding="utf-8"), registry)
        errors.extend(doc_errors)
    return registry, errors


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true", help="fail on any inconsistency")
    mode.add_argument("--summary", action="store_true", help="print counts per status")
    parser.add_argument("--registry", type=Path, default=REGISTRY)
    parser.add_argument("--doc", type=Path, default=CORRESPONDENCE)
    parser.add_argument("--repo", type=Path, default=REPO)
    args = parser.parse_args(argv)

    try:
        registry, errors = run(args.registry, args.doc, args.repo)
    except OSError as exc:
        print(f"check-qpdf-deviation-registry: {exc}", file=sys.stderr)
        return 1
    for error in errors:
        print(f"check-qpdf-deviation-registry: {error}", file=sys.stderr)
    if args.summary:
        counts = Counter(entry.status for entry in registry.values())
        for status in STATUS_MARKS:
            print(f"{status}: {counts.get(status, 0)}")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
