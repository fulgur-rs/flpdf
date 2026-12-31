#!/usr/bin/env python3
"""Record qpdf 12.4.3's linearization check and dump results for each input.

Usage: python3 generate.py <qpdf 12.4.3 binary>

Each case in cases.json runs qpdf in this directory with the input's file
name, so the file names in qpdf's messages are stable; its exit status,
stdout and stderr are stored next to this script.
"""
import json
import pathlib
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
MODES = {"show": "--show-linearization", "check": "--check-linearization"}


def main():
    qpdf = sys.argv[1]
    cases = {}
    for pdf in sorted(HERE.glob("*.pdf")):
        for mode, flag in MODES.items():
            name = f"{pdf.stem}-{mode}"
            args = [flag, pdf.name]
            cases[name] = args
            result = subprocess.run([qpdf, *args], cwd=HERE, capture_output=True)
            (HERE / f"{name}.exit").write_text(f"{result.returncode}\n")
            (HERE / f"{name}.stdout").write_bytes(result.stdout)
            (HERE / f"{name}.stderr").write_bytes(result.stderr)
    (HERE / "cases.json").write_text(json.dumps(cases, indent=2) + "\n")


if __name__ == "__main__":
    main()
