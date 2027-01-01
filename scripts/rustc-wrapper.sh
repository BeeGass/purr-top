#!/usr/bin/env bash
# Bash preserves Cargo's hyphenated binary environment variables.
if [[ ${1:-} != *clippy-driver* ]] && command -v sccache >/dev/null; then
    exec sccache "$@"
fi
exec "$@"
