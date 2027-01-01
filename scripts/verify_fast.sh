#!/usr/bin/env bash
# Run from any directory. Keep host-dependent GUI and scheduler tests explicit.
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
stage=all
if [[ $# == 2 && $1 == --stage && $2 =~ ^(0|1|2|all)$ ]]; then
    stage=$2
elif [[ $# != 0 ]]; then
    printf 'Usage: bash scripts/verify_fast.sh [--stage 0|1|2|all]\n' >&2
    exit 2
fi

if [[ $stage == 0 || $stage == all ]]; then
    python=${PYTHON:-python3}
    cargo fmt --all -- --check
    "$python" -B scripts/check_workflows.py
    "$python" -B scripts/release.py version
    "$python" -B -m unittest discover -s scripts -p 'test_*.py'
    "$python" -B scripts/guardrails/check_api_guardrails.py --root . --strict
    "$python" -B scripts/guardrails/test_guardrails_non_vacuous.py scripts/guardrails/check_api_guardrails.py
    "$python" -B scripts/gallery.py
    bash scripts/check_promotion.sh --self-test
    for f in scripts/*.sh packaging/*/*.sh gnome/install.sh tests/panel.sh widget/tests/*.sh; do bash -n "$f"; done
    sh -n packaging/linux/try.sh
    for f in gnome/*.js tests/panel.mjs; do node --check "$f"; done
fi
if [[ $stage == 1 || $stage == all ]]; then
    bash scripts/check_dependencies.sh
    cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
    cargo test --locked --workspace --all-features
    cargo test --locked -p purr-top --lib --no-default-features
    cargo test --locked -p purr-top-widget
    RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps
fi
if [[ $stage == 2 || $stage == all ]]; then
    cargo build --locked --workspace --release
    cargo build --locked --release --package purr-top-widget
fi
