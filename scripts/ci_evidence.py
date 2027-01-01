"""Reuse a full PR matrix only for the exact squash tree GitHub tested."""

import json
import os
from pathlib import Path
import re
import subprocess

__all__ = ["main"]

FULL_JOBS = {
    "release-integrity", "queue-simulation", "green", "licences",
    "linux (ubuntu-24.04)", "linux (ubuntu-24.04-arm)",
    "desktop (macos-latest)", "desktop (windows-latest)",
    "models / selection", "models / inspector",
}


def _require(condition: bool, reason: str) -> None:
    if not condition:
        raise ValueError(reason)


def _git(*args: str) -> str:
    return subprocess.check_output(["git", *args], text=True, timeout=10).strip()


def _api(repo: str, path: str) -> dict | list:
    return json.loads(subprocess.check_output(
        ["gh", "api", f"repos/{repo}/{path}"], timeout=15
    ))


def _full_run(repo: str, pr: dict, before: str, tree: str) -> int:
    head = pr["head"]["sha"]
    _require(bool(re.fullmatch("[a-f0-9]{40}", head)), "invalid PR head")
    runs = _api(repo, f"actions/workflows/ci.yml/runs?event=pull_request&head_sha={head}&per_page=2")
    _require(runs["total_count"] == 1, "missing or ambiguous PR run")
    run, = runs["workflow_runs"]
    _require(
        run["path"] == ".github/workflows/ci.yml" and run["event"] == "pull_request"
        and run["repository"]["full_name"] == run["head_repository"]["full_name"] == repo
        and run["head_sha"] == head and run["head_branch"] == pr["head"]["ref"]
        and run["status"] == "completed" and run["conclusion"] == "success",
        "no passing CI run for this PR head",
    )

    # GitHub can clear run.pull_requests after branch deletion. Its local
    # reusable workflow record still binds the PR number to the tested merge.
    models, = run["referenced_workflows"]
    merge = models["sha"]
    _require(
        bool(re.fullmatch("[a-f0-9]{40}", merge))
        and models["ref"] == f"refs/pull/{pr['number']}/merge"
        and models["path"] == f"{repo}/.github/workflows/models.yml@{merge}",
        "missing PR merge association",
    )
    tested = _api(repo, f"git/commits/{merge}")
    _require(
        tested["sha"] == merge and tested["tree"]["sha"] == tree
        and [parent["sha"] for parent in tested["parents"]] == [before, head],
        "tested tree or parents differ from the squash",
    )

    run_id, attempt = run["id"], run["run_attempt"]
    jobs = _api(repo, f"actions/runs/{run_id}/attempts/{attempt}/jobs?per_page=100")
    _require(
        jobs["total_count"] == len(jobs["jobs"]) == len(FULL_JOBS)
        and {job["name"] for job in jobs["jobs"]} == FULL_JOBS
        and all(job["run_id"] == run_id and job["run_attempt"] == attempt
                and job["head_sha"] == head and job["status"] == "completed"
                and job["conclusion"] == "success" for job in jobs["jobs"]),
        "incomplete or unsuccessful PR matrix",
    )
    return run_id


def _decision(event: dict, repo: str, sha: str) -> tuple[bool, str]:
    before = event["before"]
    _require(
        event["ref"] in ("refs/heads/dev", "refs/heads/main")
        and event["repository"]["full_name"] == repo and event["after"] == sha
        and event["forced"] is False and event["created"] is False and event["deleted"] is False
        and bool(re.fullmatch("[a-f0-9]{40}", before)),
        "unexpected push",
    )
    checked, parent, tree = _git("show", "-s", "--format=%H %P %T", "HEAD").split()
    _require(checked == sha and parent == before, "expected a single squash over the previous tip")
    pr, = _api(repo, f"commits/{sha}/pulls?per_page=2")
    _require(
        pr["state"] == "closed" and pr["merged_at"] is not None and pr["merge_commit_sha"] == sha
        and pr["base"]["ref"] == event["ref"].removeprefix("refs/heads/")
        and pr["base"]["sha"] == before
        and pr["base"]["repo"]["full_name"] == pr["head"]["repo"]["full_name"] == repo,
        "no unique merged PR on this branch and base",
    )
    run = _full_run(repo, pr, before, tree)
    evidence = f"PR #{pr['number']}, run {run}, tree {tree}"
    changed = _git("diff", "--name-only", "--no-renames", before, sha, "--",
                   ".github/workflows", ".github/actions", "scripts/ci_evidence.py",
                   "scripts/check_workflows.py", "scripts/verify_fast.sh")
    if changed:
        return False, f"{evidence}. CI definitions changed"
    return True, evidence


def main() -> None:
    """Authorize the short path explicitly. All missing evidence selects full CI."""
    reuse = False
    reason = "full run requested"
    if os.environ.get("GITHUB_EVENT_NAME") == "push":
        try:
            event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text(encoding="utf-8"))
            reuse, reason = _decision(event, os.environ["GITHUB_REPOSITORY"], os.environ["GITHUB_SHA"])
        except (KeyError, TypeError, ValueError, OSError, subprocess.SubprocessError) as error:
            reason = f"no conclusive evidence ({error})"
    print(f"{'Reuse PR matrix' if reuse else 'Full CI'}: {reason}")
    with Path(os.environ["GITHUB_OUTPUT"]).open("a", encoding="utf-8") as output:
        print(f"reuse={str(reuse).lower()}", file=output)


if __name__ == "__main__":
    main()
