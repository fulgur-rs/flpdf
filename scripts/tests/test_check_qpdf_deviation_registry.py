"""Tests for scripts/check-qpdf-deviation-registry.py."""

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
    "check_qpdf_deviation_registry",
    ROOT / "scripts" / "check-qpdf-deviation-registry.py",
)
assert _SPEC and _SPEC.loader
checker = importlib.util.module_from_spec(_SPEC)
sys.modules["check_qpdf_deviation_registry"] = checker
_SPEC.loader.exec_module(checker)


def _entry(ident="input-source", status="pending", gate="[]", decision=None, extra=""):
    lines = [
        "[[deviation]]",
        f'id = "{ident}"',
        'title = "t"',
        'class = "B"',
        f'status = "{status}"',
        'locations = ["somewhere"]',
        f"gate = {gate}",
    ]
    if decision is not None:
        lines.append(f'decision = "{decision}"')
    if extra:
        lines.append(extra)
    return "\n".join(lines) + "\n"


class RegistryTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.repo = Path(self.tmp.name)
        tests = self.repo / "tests"
        tests.mkdir()
        (tests / "gate.rs").write_text("#[test]\nfn byte_gate() {}\n", encoding="utf-8")

    def tearDown(self):
        self.tmp.cleanup()

    def load(self, text):
        return checker.load_registry(text, self.repo)

    def test_pending_entry_without_gate_is_valid(self):
        registry, errors = self.load(_entry())
        self.assertEqual(errors, [])
        self.assertEqual(registry["input-source"].status, "pending")

    def test_approved_entry_needs_gate_and_decision(self):
        _, errors = self.load(_entry(status="approved"))
        self.assertIn("registry input-source: approved entry requires decision", errors)
        self.assertIn(
            "registry input-source: approved entry requires at least one gate test",
            errors,
        )

    def test_approved_entry_with_existing_gate_is_valid(self):
        _, errors = self.load(
            _entry(status="approved", gate='["tests/gate.rs::byte_gate"]', decision="d")
        )
        self.assertEqual(errors, [])

    def test_gate_must_name_an_existing_test(self):
        cases = {
            '["no-separator"]': "must be <path>::<test>",
            '["tests/missing.rs::byte_gate"]': "does not exist",
            '["tests/gate.rs::other_test"]': "not found in tests/gate.rs",
        }
        for gate, message in cases.items():
            with self.subTest(gate=gate):
                _, errors = self.load(
                    _entry(status="approved", gate=gate, decision="d")
                )
                self.assertTrue(any(message in error for error in errors), errors)

    def test_rejected_entry_needs_decision(self):
        _, errors = self.load(_entry(status="rejected"))
        self.assertEqual(errors, ["registry input-source: rejected entry requires decision"])

    def test_rejects_malformed_entries(self):
        cases = {
            "invalid TOML": "[[deviation]\n",
            "no [[deviation]] entries": "",
            "unknown top-level keys": 'other = 1\n' + _entry(),
            "missing title": '[[deviation]]\nid = "x"\nclass = "B"\nstatus = "pending"\nlocations = ["a"]\ngate = []\n',
            "unknown fields": _entry(extra='owner = "me"'),
            "must be a lowercase slug": _entry(ident="Bad_ID"),
            "duplicate id": _entry() + _entry(),
            "class must be one of": _entry().replace('class = "B"', 'class = "D"'),
            "status must be": _entry(status="maybe"),
            "locations must be a list of strings": _entry().replace(
                'locations = ["somewhere"]', 'locations = "somewhere"'
            ),
            "locations must not be empty": _entry().replace(
                'locations = ["somewhere"]', "locations = []"
            ),
            "title must be a non-empty string": _entry().replace('title = "t"', 'title = ""'),
        }
        for message, text in cases.items():
            with self.subTest(message=message):
                _, errors = self.load(text)
                self.assertTrue(any(message in error for error in errors), errors)


class DocumentTests(unittest.TestCase):
    registry = {
        "input-source": checker.Deviation("input-source", "pending"),
        "deflate-backend": checker.Deviation("deflate-backend", "approved"),
    }

    def check(self, text):
        return checker.check_document(text, self.registry)

    def test_tagged_marks_matching_the_registry_pass(self):
        refs, errors = self.check(
            "| a | ⚪? `dev:input-source` |\n⚪✔ `dev:deflate-backend` (A) text\n"
        )
        self.assertEqual(errors, [])
        self.assertEqual(refs["input-source"], 1)

    def test_untagged_mark_is_an_error(self):
        _, errors = self.check(
            "| a | ⚪ |\n⚪? `dev:input-source` ⚪✔ `dev:deflate-backend`\n"
        )
        self.assertEqual(
            errors,
            ["correspondence:1: every ⚪ must be written as ⚪<?|✔|✘> `dev:<id>`"],
        )

    def test_prose_marker_exempts_a_line(self):
        _, errors = self.check(
            "| ⚪ | legend | <!-- deviation-prose -->\n"
            "⚪? `dev:input-source` ⚪✔ `dev:deflate-backend`\n"
        )
        self.assertEqual(errors, [])

    def test_status_mismatch_and_unknown_id(self):
        _, errors = self.check(
            "⚪✔ `dev:input-source` ⚪? `dev:deflate-backend` ⚪? `dev:nope`\n"
        )
        self.assertIn(
            "correspondence:1: dev:input-source is pending in the registry and must be marked ⚪?",
            errors,
        )
        self.assertIn(
            "correspondence:1: dev:deflate-backend is approved in the registry and must be marked ⚪✔",
            errors,
        )
        self.assertIn("correspondence:1: unknown deviation id 'nope'", errors)

    def test_every_registry_entry_must_be_referenced(self):
        _, errors = self.check("⚪? `dev:input-source`\n")
        self.assertEqual(
            errors,
            ["registry deflate-backend: not referenced from qpdf-correspondence.md"],
        )


class CliTests(unittest.TestCase):
    def test_repository_registry_and_document_are_consistent(self):
        stdout, stderr = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
            rc = checker.main(["--check"])
        self.assertEqual(rc, 0, stderr.getvalue())

    def test_summary_counts_statuses(self):
        stdout = io.StringIO()
        with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(io.StringIO()):
            rc = checker.main(["--summary"])
        self.assertEqual(rc, 0)
        self.assertRegex(stdout.getvalue(), r"pending: \d+\napproved: \d+\nrejected: \d+\n")

    def test_missing_file_is_an_error_without_traceback(self):
        stderr = io.StringIO()
        with contextlib.redirect_stderr(stderr):
            rc = checker.main(["--check", "--registry", "/nonexistent.toml"])
        self.assertEqual(rc, 1)
        self.assertIn("check-qpdf-deviation-registry:", stderr.getvalue())

    def test_inconsistency_exits_one(self):
        with tempfile.TemporaryDirectory() as tmp:
            registry = Path(tmp) / "r.toml"
            doc = Path(tmp) / "d.md"
            registry.write_text(_entry(), encoding="utf-8")
            doc.write_text("⚪ untagged\n", encoding="utf-8")
            stderr = io.StringIO()
            with contextlib.redirect_stderr(stderr):
                rc = checker.main(
                    ["--check", "--registry", str(registry), "--doc", str(doc), "--repo", tmp]
                )
        self.assertEqual(rc, 1)
        self.assertIn("every ⚪ must be written", stderr.getvalue())


if __name__ == "__main__":
    unittest.main()
