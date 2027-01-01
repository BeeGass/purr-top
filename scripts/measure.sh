#!/usr/bin/env bash
# Compare identical synthetic queues on the working tree and a published ref.
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
project=$PWD
cache=${CARGO_TARGET_DIR:-target}/measure
[[ $cache == /* ]] || cache=$project/$cache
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
    printf 'reference %s\n' "$ref" >&2
fi
# An archive preserves source mtimes. Separate build trees prevent a newer
# check-out's library from satisfying an older archive's freshness check.
export CARGO_TARGET_DIR="$cache/$revision"
export CARGO_BUILD_BUILD_DIR="$CARGO_TARGET_DIR"
# Compare the algorithm changes at the first release's optimization settings.
export CARGO_PROFILE_RELEASE_LTO=false
export CARGO_PROFILE_RELEASE_STRIP=none
cargo test --release --locked --bin purr-top ui::measure::measure_queue_paths -- \
  --exact --ignored --nocapture --test-threads=1 | awk -F, '
    $1 == "measurement" {
        if (NF != 6 || $2 !~ /^(panel|tick|navigation|turnover|search|priority|frame)$/ ||
            $3 !~ /^(24|1000|25000)$/ || seen[$2,$3]++) exit 1
        for (i = 4; i <= 6; i++) if ($i !~ /^[0-9]+$/) exit 1
        rows[++n] = $0
    }
    END {
        if (n != 21) { print "Incomplete benchmark output" > "/dev/stderr"; exit 1 }
        print "measurement,path,jobs,median_ns,second_ns,penultimate_ns"
        for (i = 1; i <= n; i++) print rows[i]
    }'
