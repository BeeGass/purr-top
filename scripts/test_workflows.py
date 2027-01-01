"""Regression cases for workflow changes that can silently bypass a check."""

from pathlib import Path
import tempfile
import unittest

import yaml

from check_workflows import ROOT, _check

__all__ = []


class WorkflowTests(unittest.TestCase):
    def test_pins_apply_to_steps_and_reusable_workflows(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "fixture.yml"
            for job in ("uses: org/repo/.github/workflows/build.yml@main",
                        "steps: [{uses: 'actions/checkout@v7'}]"):
                path.write_text(f"jobs:\n  fixture:\n    {job}\n", encoding="utf-8")
                with self.assertRaisesRegex(ValueError, "commit SHA"):
                    _check(path)

    def test_incomplete_gates(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            for name, job, field, replacement, message in [
                ("ci.yml", "green", "needs", ["release-integrity"], "every other"),
                ("ci.yml", "queue-simulation", "if", "false", "every CI event"),
                ("ci.yml", "linux", "if", "github.event_name != 'push'", "default to full"),
                ("release.yml", "publish", "if", "startsWith(github.ref, 'refs/tags/')", "tag push"),
                ("release.yml", "archives", "strategy", {"matrix": {"include": []}}, "inventory"),
                ("release.yml", "prepare", "needs", ["archives"], "package installs"),
                ("release.yml", "archives", "permissions", {"packages": "write"}, "registry"),
            ]:
                with self.subTest(job=job):
                    source = ROOT / ".github/workflows" / name
                    workflow = yaml.safe_load(source.read_text(encoding="utf-8"))
                    workflow["jobs"][job][field] = replacement
                    path = Path(tmp) / name
                    path.write_text(yaml.safe_dump(workflow), encoding="utf-8")
                    with self.assertRaisesRegex(ValueError, message):
                        _check(path)
