"""Exercise the push planner against GitHub-shaped responses and the real green gate."""

from contextlib import redirect_stdout
from io import StringIO
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import yaml

import ci_evidence as ci

__all__ = []
REPO = "owner/project"
BEFORE, HEAD, MERGE, PUSH, TREE = (c * 40 for c in "abcde")
WORKFLOWS = Path(__file__).resolve().parents[1] / ".github/workflows"


class EvidenceTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = Path(self.enterContext(tempfile.TemporaryDirectory()))
        repo = {"full_name": REPO}
        self.event = dict(repository=repo, before=BEFORE, after=PUSH, ref="refs/heads/dev",
                          forced=False, created=False, deleted=False)
        self.pr = dict(number=8, state="closed", merged_at="2027-01-01T00:00:00Z",
                       merge_commit_sha=PUSH, base=dict(repo=repo, ref="dev", sha=BEFORE),
                       head=dict(repo=repo, ref="topic", sha=HEAD))
        self.run = dict(
            id=12, run_attempt=2, repository=repo, head_repository=repo,
            head_sha=HEAD, head_branch="topic", event="pull_request", path=".github/workflows/ci.yml",
            status="completed", conclusion="success", pull_requests=[],
            referenced_workflows=[dict(ref="refs/pull/8/merge", sha=MERGE,
                                       path=f"{REPO}/.github/workflows/models.yml@{MERGE}")],
        )
        self.merge = dict(sha=MERGE, tree=dict(sha=TREE), parents=[dict(sha=BEFORE), dict(sha=HEAD)])
        self.jobs = [dict(name=name, run_id=12, run_attempt=2, head_sha=HEAD,
                          status="completed", conclusion="success") for name in ci.FULL_JOBS]
        self.records = {
            f"commits/{PUSH}/pulls?per_page=2": [self.pr],
            f"actions/workflows/ci.yml/runs?event=pull_request&head_sha={HEAD}&per_page=2":
                dict(total_count=1, workflow_runs=[self.run]),
            f"git/commits/{MERGE}": self.merge,
            "actions/runs/12/attempts/2/jobs?per_page=100":
                dict(total_count=len(self.jobs), jobs=self.jobs),
        }

    def _reuse(self, event: str = "push", changed: str = "", parents: str = BEFORE) -> bool:
        payload = self.tmp / "event"
        payload.write_text(json.dumps(self.event), encoding="utf-8")
        output = self.tmp / "output"
        output.write_text("", encoding="utf-8")
        with (
            patch.dict(os.environ, GITHUB_EVENT_NAME=event, GITHUB_EVENT_PATH=str(payload),
                       GITHUB_OUTPUT=str(output), GITHUB_REPOSITORY=REPO, GITHUB_SHA=PUSH),
            patch.object(ci, "_git", side_effect=[f"{PUSH} {parents} {TREE}", changed]),
            patch.object(ci, "_api", side_effect=lambda repo, path: self.records[path]) as api,
            redirect_stdout(StringIO()),
        ):
            ci.main()
            if event != "push":
                api.assert_not_called()
        result = output.read_text(encoding="utf-8")
        self.assertIn(result, ("reuse=true\n", "reuse=false\n"))
        return result == "reuse=true\n"

    def test_exact_squash_on_either_branch_survives_branch_deletion(self) -> None:
        self.assertTrue(self._reuse())
        self.event["ref"] = "refs/heads/main"
        self.pr["base"]["ref"] = "main"
        self.assertTrue(self._reuse())

    def test_full_runs_and_unexpected_pushes(self) -> None:
        for event in ("pull_request", "schedule", "workflow_dispatch"):
            self.assertFalse(self._reuse(event))
        self.assertFalse(self._reuse(changed=".github/workflows/models.yml"))
        self.assertFalse(self._reuse(parents=f"{BEFORE} {HEAD}"))
        self.assertFalse(self._reuse(parents=HEAD))
        for field in ("forced", "created", "deleted"):
            with patch.dict(self.event, {field: True}):
                self.assertFalse(self._reuse())

    def test_stale_forked_failed_or_incomplete_evidence_falls_back(self) -> None:
        for record, field, value in (
            (self.pr, "merge_commit_sha", HEAD), (self.pr, "merged_at", None),
            (self.pr["base"], "ref", "main"), (self.pr["base"], "sha", TREE),
            (self.pr["head"], "repo", {"full_name": "other/project"}),
            (self.run, "event", "push"), (self.run, "path", ".github/workflows/other.yml"),
            (self.run, "conclusion", "failure"), (self.run, "referenced_workflows", []),
            (self.run["referenced_workflows"][0], "ref", "refs/pull/9/merge"),
            (self.merge["tree"], "sha", HEAD), (self.merge["parents"][0], "sha", TREE),
            (self.merge["parents"][1], "sha", BEFORE),
            (self.jobs[0], "run_attempt", 1), (self.jobs[0], "name", "unrelated"),
            (self.jobs[0], "conclusion", "skipped"), (self.jobs[0], "conclusion", "cancelled"),
        ):
            with self.subTest(field=field, value=value), patch.dict(record, {field: value}):
                self.assertFalse(self._reuse())
        self.jobs.pop()
        self.assertFalse(self._reuse())

    def test_ambiguous_or_unavailable_github_data(self) -> None:
        self.records[f"commits/{PUSH}/pulls?per_page=2"].append(self.pr)
        self.assertFalse(self._reuse())
        self.records.clear()
        self.assertFalse(self._reuse())
        with patch.object(ci, "_decision", side_effect=subprocess.TimeoutExpired("gh", 15)):
            self.assertFalse(self._reuse())


class GateTests(unittest.TestCase):
    def test_only_a_verified_push_can_skip_the_matrix(self) -> None:
        jobs = yaml.safe_load((WORKFLOWS / "ci.yml").read_text(encoding="utf-8"))["jobs"]
        results = {name: {"result": "success", "outputs": {}} for name in jobs["green"]["needs"]}

        def passes(event: str) -> bool:
            env = dict(os.environ, GITHUB_EVENT_NAME=event, RESULTS=json.dumps(results))
            return subprocess.run(
                ["bash", "-e", "-c", jobs["green"]["steps"][0]["run"]],
                env=env, capture_output=True, check=False,
            ).returncode == 0

        self.assertTrue(passes("pull_request"))
        self.assertTrue(passes("push"))
        for name in ("linux", "desktop", "licences", "models"):
            results[name]["result"] = "skipped"
        self.assertFalse(passes("push"))
        results["release-integrity"]["outputs"]["reuse"] = "true"
        self.assertTrue(passes("push"))
        for event in ("pull_request", "workflow_dispatch", "schedule"):
            self.assertFalse(passes(event))
        for name in results:
            with patch.dict(results[name], result="failure"):
                self.assertFalse(passes("push"))
        for name in ("release-integrity", "queue-simulation"):
            with patch.dict(results[name], result="skipped"):
                self.assertFalse(passes("push"))
