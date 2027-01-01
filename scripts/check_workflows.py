"""Check the automation contracts shared by PRs, promotions and releases."""

import os
from pathlib import Path
import re
import shutil
import subprocess

import yaml

from release import TARGETS

__all__ = ["main"]
ROOT = Path(__file__).resolve().parents[1]
PUBLISH = "github.event_name == 'push' && startsWith(github.ref, 'refs/tags/v')"


def _check(path: Path) -> None:
    jobs = yaml.safe_load(path.read_text(encoding="utf-8"))["jobs"]
    for name, job in jobs.items():
        for item in [job, *job.get("steps", [])]:
            if "uses" not in item:
                continue
            action = item["uses"]
            if action.startswith("./"):
                continue
            if not re.fullmatch(r"[\w./-]+/[\w./-]+@[0-9a-f]{40}", action):
                raise ValueError(f"{path}:{name} needs a full commit SHA for {action!r}")

    if path.name == "ci.yml":
        required = set(jobs) - {"green"}
        if "release-integrity" not in required or set(jobs["green"]["needs"]) != required:
            raise ValueError("green must depend on release-integrity and every other CI job")
        for name in ("release-integrity", "queue-simulation"):
            if "if" in jobs[name] or "needs" in jobs[name]:
                raise ValueError(f"{name} must run independently on every CI event")
        for name in ("desktop", "linux", "licences", "models"):
            if (jobs[name].get("needs") != "release-integrity"
                    or jobs[name].get("if") != "needs.release-integrity.outputs.reuse != 'true'"):
                raise ValueError(f"{name} must default to full CI without verified evidence")
    if path.name == "release.yml":
        matrix = jobs["archives"]["strategy"]["matrix"]["include"]
        if sorted(row["target"] for row in matrix) != sorted(TARGETS):
            raise ValueError("Archive targets differ from the release inventory")
        publish = jobs["publish"]
        if publish.get("if") != PUBLISH or "prepare" not in publish["needs"]:
            raise ValueError("Publication must follow preparation on a version tag push")
        if "install" not in jobs["prepare"]["needs"]:
            raise ValueError("Release preparation requires clean package installs")
        for name, job in jobs.items():
            if (job.get("permissions", {}).get("packages") == "write") != (name == "publish"):
                raise ValueError("Only tag publication may write registry packages")


def main() -> None:
    """Enforce immutable action pins and run actionlint when installed."""
    folder = ROOT / ".github/workflows"
    paths = sorted(path for path in folder.iterdir() if path.suffix in {".yml", ".yaml"})
    for name in ("ci.yml", "release.yml", "main-pr-policy.yml", "no-harness-on-main.yml", "title.yml"):
        if folder / name not in paths:
            raise SystemExit(f"Missing required workflow {name}")
    for path in paths:
        _check(path)
    print(f"Checked action pins and job dependencies across {len(paths)} workflows.")
    linter = os.environ.get("ACTIONLINT") or shutil.which("actionlint")
    if linter:
        subprocess.run([linter, *paths], cwd=ROOT, check=True)
    else:
        print("Install actionlint for the additional syntax checks required in CI.")


if __name__ == "__main__":
    main()
