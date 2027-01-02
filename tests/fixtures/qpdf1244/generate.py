#!/usr/bin/env python3
"""Record qpdf 12.4.4's results for the behaviour that changed in 12.4.4.

Usage: python3 generate.py <qpdf 12.4.4 binary>

Each case runs qpdf in a scratch copy of this directory, so the file names in
qpdf's messages are stable and written outputs (a.pdf) do not land here; its
exit status, stdout and stderr are stored next to this script.
"""
import json
import pathlib
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent

CASES = {
    # Object streams needed to read another object stream, and a stream used
    # as another stream's /Length.
    "issue-3v42a": ["issue-3v42a.pdf", "a.pdf"],
    "issue-3v42b": ["issue-3v42b.pdf", "a.pdf"],
    "issue-3v42c": ["issue-3v42c.pdf", "a.pdf"],
    "issue-3v42d": ["issue-3v42d.pdf", "a.pdf"],
    "issue-3v42e": ["issue-3v42e.pdf", "a.pdf"],
    # An empty RC4 key.
    "issue-3pf6": ["--password-is-hex-key", "--password=", "issue-3pf6.pdf", "a.pdf"],
    # JSON encryption methods: from V 4 on, a missing filter is Identity.
    "nontrivial-crypt-filter-json": [
        "--json=2",
        "--json-key=encrypt",
        "nontrivial-crypt-filter.pdf",
        "--password=asdfqwer",
    ],
    # A name tree whose nodes are reachable more than once.
    "issue-qm2v-check": ["--check", "issue-qm2v.pdf"],
    # The revisit stop while moving to a sibling that is left to visit.
    "issue-qm2v-siblings": ["--list-attachments", "issue-qm2v-siblings.pdf"],
    # A sibling that cannot be descended into is skipped.
    "name-tree-empty-kid": ["--list-attachments", "name-tree-empty-kid.pdf"],
    # Linearization hint table bounds.
    "linearization-page-nshared-objects": ["--check", "linearization-page-nshared-objects.pdf"],
    "issue-xp7qa": ["--check", "issue-xp7qa.pdf"],
    "issue-xp7qb": ["--check", "issue-xp7qb.pdf"],
    "issue-xp7qc": ["--check", "issue-xp7qc.pdf"],
    "issue-47qh": ["--check", "issue-47qh.pdf"],
    # /T pointing at whitespace that ends the file.
    "issue-rqp2": ["--check", "issue-rqp2.pdf"],
    "linearized-no-pages": ["--check-linearization", "linearized-no-pages.pdf"],
    # "." in --pages with --empty.
    "empty-pages-dot": ["--empty", "--pages", ".", "1", "--", "a.pdf"],
    # The AcroForm field traversal (forms-*.pdf come from make-forms.py).
    "forms-bad-fields": ["--json=2", "--json-key=acroform", "forms-bad-fields.pdf"],
    "forms-kid-parents": ["--json=2", "--json-key=acroform", "forms-kid-parents.pdf"],
    "forms-deep": ["--json=2", "--json-key=acroform", "forms-deep.pdf"],
    "forms-long-names": ["--json=2", "--json-key=acroform", "forms-long-names.pdf"],
}


def main():
    qpdf = sys.argv[1]
    with tempfile.TemporaryDirectory() as scratch:
        for pdf in HERE.glob("*.pdf"):
            shutil.copy(pdf, scratch)
        for name, args in CASES.items():
            result = subprocess.run([qpdf, *args], cwd=scratch, capture_output=True)
            (HERE / f"{name}.exit").write_text(f"{result.returncode}\n")
            (HERE / f"{name}.stdout").write_bytes(result.stdout)
            (HERE / f"{name}.stderr").write_bytes(result.stderr)
    (HERE / "cases.json").write_text(json.dumps(CASES, indent=2) + "\n")


if __name__ == "__main__":
    main()
