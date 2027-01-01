#!/usr/bin/env bash
# Compare identical synthetic queues on the working tree and a published ref.
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
project=$PWD
cache=$(realpath -m -- "${CARGO_TARGET_DIR:-$project/target}/measure")
revision=worktree
if [[ $# -gt 1 ]]; then
    printf 'Usage: bash scripts/measure.sh [reference-commit]\n' >&2
    exit 2
fi
if [[ $# == 1 ]]; then
    ref=$(git rev-parse --verify --end-of-options "$1^{commit}")
    revision=$ref
    scratch=$(mktemp -d)
    trap 'rm -rf -- "$scratch"' EXIT
    git archive "$ref" | tar -x -C "$scratch"
    cp "$project/src/ui/measure.rs" "$scratch/src/ui/measure.rs"
    cd "$scratch"
    if ! grep -q '^mod measure;' src/ui/mod.rs; then
        printf '\n#[cfg(test)]\nmod measure;\n' >> src/ui/mod.rs
    fi
    printf 'reference %s\n' "$ref"
fi
# An archive preserves source mtimes. Separate build trees prevent a newer
# check-out's library from satisfying an older archive's freshness check.
export CARGO_TARGET_DIR="$cache/$revision"
export CARGO_BUILD_BUILD_DIR="$CARGO_TARGET_DIR"
# Compare the algorithm changes at the first release's optimization settings.
export CARGO_PROFILE_RELEASE_LTO=false
export CARGO_PROFILE_RELEASE_STRIP=none
printf 'measurement,path,jobs,median_ns,second_ns,penultimate_ns\n'
cargo test --release --locked --bin purr-top ui::measure::measure_queue_paths -- \
  --exact --ignored --nocapture --test-threads=1
