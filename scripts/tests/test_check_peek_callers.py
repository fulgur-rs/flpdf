"""Tests for scripts/check-peek-callers.py."""

from __future__ import annotations

import contextlib
import importlib.util
import io
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
_SPEC = importlib.util.spec_from_file_location(
    "check_peek_callers", ROOT / "scripts" / "check-peek-callers.py"
)
assert _SPEC and _SPEC.loader
checker = importlib.util.module_from_spec(_SPEC)
sys.modules["check_peek_callers"] = checker
_SPEC.loader.exec_module(checker)


def _tree(files: dict[str, str]) -> Path:
    root = Path(tempfile.mkdtemp())
    for rel, text in files.items():
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    return root


def _run(root: Path, *flags: str) -> tuple[int, str, str]:
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        rc = checker.main(["--root", str(root), *flags])
    return rc, out.getvalue(), err.getvalue()


class CheckPeekCallersTests(unittest.TestCase):
    def test_production_call_outside_the_object_layer_fails(self) -> None:
        root = _tree({"crates/flpdf/src/pages.rs": "let n = h.peek_as_integer();\n"})
        rc, out, err = _run(root, "--check")
        self.assertEqual(rc, 1)
        self.assertIn("crates/flpdf/src/pages.rs:1:", out)
        self.assertIn("1 non-resolving", err)

    def test_every_peek_reader_is_detected(self) -> None:
        names = ["as_boolean", "as_real", "as_name", "as_string", "as_integer",
                 "as_array", "as_dictionary", "is_null"]
        text = "".join(f"h.peek_{name}();\n" for name in names)
        root = _tree({"crates/flpdf/src/pages.rs": text})
        self.assertEqual(len(checker.find_violations(root)), len(names))

    def test_object_layer_and_test_files_are_allowed(self) -> None:
        files = {rel: "h.peek_is_null();\n" for rel in checker.ALLOWED}
        files["crates/flpdf/tests/x.rs"] = "h.peek_is_null();\n"
        files["crates/flpdf/src/json/input_tests.rs"] = "h.peek_is_null();\n"
        files["crates/flpdf/src/pages/foo_test.rs"] = "h.peek_is_null();\n"
        rc, out, _ = _run(_tree(files), "--check")
        self.assertEqual(rc, 0)
        self.assertIn("OK", out)

    def test_definitions_and_resolving_calls_are_not_flagged(self) -> None:
        text = "pub(crate) fn peek_is_null(&self) -> bool {}\nh.is_null();\nh.as_integer();\n"
        root = _tree({"crates/flpdf/src/pages.rs": text})
        self.assertEqual(checker.find_violations(root), [])

    def test_report_mode_lists_without_failing(self) -> None:
        root = _tree({"crates/flpdf/src/pages.rs": "h.peek_as_name();\n"})
        rc, out, _ = _run(root)
        self.assertEqual(rc, 0)
        self.assertIn("pages.rs:1:", out)

    def test_repository_passes(self) -> None:
        self.assertEqual(checker.find_violations(ROOT), [])


if __name__ == "__main__":
    unittest.main()
