#!/usr/bin/env python3
"""Record qpdf 12.4.3's output for each `--global` case.

Usage: generate.py QPDF

Each `<name>.args` holds one command-line argument per line. This writes
`<name>.out`: the exit code of `qpdf <args>` run in this directory on the
first line, then stdout, then stderr. Output files go to a temporary name
that the run removes.
"""

import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))


def main():
    qpdf = sys.argv[1]
    for entry in sorted(os.listdir(HERE)):
        if not entry.endswith(".args"):
            continue
        with open(os.path.join(HERE, entry), encoding="utf-8") as f:
            args = f.read().splitlines()
        result = subprocess.run([qpdf] + args, cwd=HERE, capture_output=True)
        with open(os.path.join(HERE, entry[: -len(".args")] + ".out"), "wb") as f:
            f.write(b"%d\n" % result.returncode + result.stdout + result.stderr)
    out = os.path.join(HERE, "out.pdf")
    if os.path.exists(out):
        os.remove(out)


if __name__ == "__main__":
    main()
